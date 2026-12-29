//! What a namespace uses, what it may use, and whether all of it fits on the servers.

use super::{GRANT, MANAGER};
use crate::k8s::quantity;
use crate::k8s::rights::{explain, list as list_all, within};
use k8s_openapi::api::core::v1::{Container, LimitRange, Namespace, Node, PersistentVolumeClaim, Pod, PodSpec, ResourceQuota};
use kube::api::{DeleteParams, ObjectMeta, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// The quota and the limit range that this app writes. Others in the namespace are left alone.
pub const NAME: &str = "infra-panel";
/// What a container gets that names no memory. Without it a quota would refuse the container.
const DEFAULT_KEPT: &str = "64Mi";
const DEFAULT_MOST: &str = "256Mi";
const DEFAULT_MOST_BYTES: i64 = 256 * MIB;
const NEAR_FULL_PERCENT: i64 = 80;
const MIB: i64 = 1024 * 1024;

/// The label that says which pods a namespace refuses.
pub const POD_SECURITY: &str = "pod-security.kubernetes.io/enforce";

const KEPT: &str = "requests.memory";
const MOST: &str = "limits.memory";
const PODS: &str = "pods";
const STORAGE: &str = "requests.storage";

/// Bytes, and a number of pods. `None` = no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Amounts {
    /// All memory requests together. Kubernetes keeps this much free for the pods that run.
    pub kept: Option<i64>,
    /// What it may grow to.
    pub most: Option<i64>,
    pub pods: Option<i64>,
    pub storage: Option<i64>,
}

/// For the audit log.
impl std::fmt::Display for Amounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mebibytes = |n: Option<i64>| n.map_or("no limit".to_string(), |n| format!("{} Mi", n / MIB));
        let pods = self.pods.map_or("no limit".to_string(), |n| n.to_string());
        write!(f, "memory {} to {}, pods {pods}, storage {}", mebibytes(self.kept), mebibytes(self.most), mebibytes(self.storage))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NamespaceUse {
    pub namespace: String,
    pub exists: bool,
    pub now: Amounts,
    /// The strictest of all quotas.
    pub allowed: Amounts,
    /// What this app set.
    pub own: Option<Amounts>,
    /// Quotas and limit ranges from somewhere else. They count too.
    pub others: Vec<String>,
    /// Workloads with a container that names no memory limit.
    pub no_limit: Vec<String>,
    /// Those of them that ask for more than the limit they would get: Kubernetes refuses that.
    pub refused: Vec<String>,
    /// Its part of `Capacity::kept`.
    pub counted: i64,
    /// Which of the limits are almost reached: `memory`, `pods`, `storage`.
    pub almost_full: Vec<String>,
}

/// Memory for pods, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Capacity {
    pub total: i64,
    /// When the biggest server is off.
    pub one_off: i64,
    /// Kept by every namespace: its quota, or what it keeps now when that is more.
    pub kept: i64,
}

pub struct Found {
    pub namespaces: Vec<Namespace>,
    pub quotas: Vec<ResourceQuota>,
    pub ranges: Vec<LimitRange>,
    pub pods: Vec<Pod>,
    pub claims: Vec<PersistentVolumeClaim>,
    pub nodes: Vec<Node>,
}

pub async fn read(client: &Client) -> Result<Found, String> {
    let (namespaces, quotas, ranges, pods, claims, nodes) = tokio::try_join!(
        list_all(client, "list namespaces"),
        list_all(client, "list resource quotas"),
        list_all(client, "list limit ranges"),
        list_all(client, "list pods"),
        list_all(client, "list volume claims"),
        list_all(client, "list nodes"),
    )?;
    Ok(Found { namespaces, quotas, ranges, pods, claims, nodes })
}

fn memory(container: &Container, limit: bool) -> Option<i64> {
    let resources = container.resources.as_ref()?;
    let of = |amounts: &Option<BTreeMap<String, _>>| amounts.as_ref()?.get("memory").and_then(|q: &k8s_openapi::apimachinery::pkg::api::resource::Quantity| quantity::bytes(&q.0));
    if limit { of(&resources.limits) } else { of(&resources.requests) }
}

/// As Kubernetes counts a pod: its containers, or a bigger one that runs before them. A helper
/// that goes on running (`restartPolicy: Always`) counts with the containers.
fn pod_memory(spec: &PodSpec, limit: bool) -> i64 {
    let mut helpers = 0;
    let mut start = 0;
    for container in spec.init_containers.iter().flatten() {
        let own = memory(container, limit).unwrap_or(0);
        if container.restart_policy.as_deref() == Some("Always") {
            helpers += own;
            start = start.max(helpers);
        } else {
            start = start.max(helpers + own);
        }
    }
    let run: i64 = spec.containers.iter().filter_map(|c| memory(c, limit)).sum();
    (run + helpers).max(start)
}

fn ended(pod: &Pod) -> bool {
    matches!(pod.status.as_ref().and_then(|s| s.phase.as_deref()), Some("Succeeded" | "Failed"))
}

/// The workload's name, without what Kubernetes adds for each version of a Deployment.
fn owner(pod: &Pod) -> String {
    let own = pod.metadata.name.clone().unwrap_or_default();
    let Some(owner) = pod.metadata.owner_references.iter().flatten().next() else { return own };
    match (owner.kind.as_str(), owner.name.rsplit_once('-')) {
        ("ReplicaSet", Some((deployment, _))) => deployment.to_string(),
        _ => owner.name.clone(),
    }
}

/// The workloads with such a container, also one that runs before the others.
fn owners<'a>(pods: impl Iterator<Item = &'a Pod>, wanted: impl Fn(&Container) -> bool) -> Vec<String> {
    let has = |spec: &PodSpec| spec.containers.iter().chain(spec.init_containers.iter().flatten()).any(&wanted);
    let names: BTreeSet<String> = pods.filter(|p| !ended(p) && p.spec.as_ref().is_some_and(has)).map(owner).collect();
    names.into_iter().collect()
}

fn refused<'a>(pods: impl Iterator<Item = &'a Pod>) -> Vec<String> {
    owners(pods, |c| memory(c, true).is_none() && memory(c, false).is_some_and(|asked| asked > DEFAULT_MOST_BYTES))
}

fn hard(quota: &ResourceQuota) -> Amounts {
    let amounts = quota.spec.as_ref().and_then(|s| s.hard.as_ref());
    let of = |names: &[&str]| names.iter().filter_map(|name| amounts?.get(*name).and_then(|q| quantity::bytes(&q.0))).min();
    // `memory` is the short name of `requests.memory`.
    Amounts { kept: of(&[KEPT, "memory"]), most: of(&[MOST]), pods: of(&[PODS, "count/pods"]), storage: of(&[STORAGE]) }
}

/// It counts some pods only, so it says nothing about the namespace.
fn is_partial(quota: &ResourceQuota) -> bool {
    quota.spec.as_ref().is_some_and(|s| s.scopes.as_ref().is_some_and(|list| !list.is_empty()) || s.scope_selector.is_some())
}

fn smaller(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    a.into_iter().chain(b).min()
}

fn of_namespace<'a, K: kube::Resource<DynamicType = ()>>(all: &'a [K], namespace: &'a str) -> impl Iterator<Item = &'a K> {
    all.iter().filter(move |one| one.meta().namespace.as_deref() == Some(namespace))
}

fn name<K: kube::Resource<DynamicType = ()>>(object: &K) -> String {
    object.meta().name.clone().unwrap_or_default()
}

pub fn of(found: &Found, namespace: &str) -> NamespaceUse {
    let pods: Vec<&Pod> = of_namespace(&found.pods, namespace).filter(|p| !ended(p)).collect();
    let specs = || pods.iter().filter_map(|p| p.spec.as_ref());
    let claimed = |claim: &PersistentVolumeClaim| quantity::bytes(&claim.spec.as_ref()?.resources.as_ref()?.requests.as_ref()?.get("storage")?.0);
    let now = Amounts {
        kept: Some(specs().map(|s| pod_memory(s, false)).sum()),
        most: Some(specs().map(|s| pod_memory(s, true)).sum()),
        pods: Some(pods.len() as i64),
        storage: Some(of_namespace(&found.claims, namespace).filter_map(claimed).sum()),
    };

    let mut allowed = Amounts::default();
    let mut own = None;
    let mut others = Vec::new();
    for quota in of_namespace(&found.quotas, namespace) {
        let one = hard(quota);
        if name(quota) == NAME {
            own = Some(one);
        } else {
            others.push(format!("ResourceQuota {}", name(quota)));
        }
        if !is_partial(quota) {
            allowed = Amounts {
                kept: smaller(allowed.kept, one.kept),
                most: smaller(allowed.most, one.most),
                pods: smaller(allowed.pods, one.pods),
                storage: smaller(allowed.storage, one.storage),
            };
        }
    }
    others.extend(of_namespace(&found.ranges, namespace).filter(|r| name(*r) != NAME).map(|r| format!("LimitRange {}", name(r))));

    let full = |used: Option<i64>, allowed: Option<i64>| matches!((used, allowed), (Some(u), Some(a)) if u > 0 && u.saturating_mul(100) > a.saturating_mul(NEAR_FULL_PERCENT));
    let almost_full = [
        ("memory", full(now.kept, allowed.kept) || full(now.most, allowed.most)),
        ("pods", full(now.pods, allowed.pods)),
        ("storage", full(now.storage, allowed.storage)),
    ];
    let on_counted = pods.iter().filter(|p| {
        let node = p.spec.as_ref().and_then(|s| s.node_name.as_deref());
        node.is_none_or(|node| !found.nodes.iter().any(|n| name(n) == node && !takes_pods(n)))
    });
    let kept_there: i64 = on_counted.filter_map(|p| p.spec.as_ref()).map(|s| pod_memory(s, false)).sum();
    NamespaceUse {
        namespace: namespace.to_string(),
        exists: found.namespaces.iter().any(|n| name(n) == namespace),
        now,
        allowed,
        own,
        others,
        no_limit: owners(pods.iter().copied(), |c| memory(c, true).is_none()),
        refused: refused(pods.iter().copied()),
        counted: allowed.kept.unwrap_or(0).max(kept_there),
        almost_full: almost_full.into_iter().filter(|(_, full)| *full).map(|(name, _)| name.to_string()).collect(),
    }
}

/// A server that takes ordinary pods.
fn takes_pods(node: &Node) -> bool {
    let Some(spec) = &node.spec else { return true };
    spec.unschedulable != Some(true) && !spec.taints.iter().flatten().any(|t| t.effect == "NoSchedule" || t.effect == "NoExecute")
}

/// `None` when no server takes pods.
pub fn capacity(found: &Found) -> Option<Capacity> {
    let room = |node: &Node| quantity::bytes(&node.status.as_ref()?.allocatable.as_ref()?.get("memory")?.0);
    let rooms: Vec<i64> = found.nodes.iter().filter(|n| takes_pods(n)).filter_map(room).collect();
    let total: i64 = rooms.iter().sum();
    let biggest = rooms.iter().max()?;
    Some(Capacity { total, one_off: total - biggest, kept: found.namespaces.iter().map(|n| of(found, &name(n)).counted).sum() })
}

/// What the person typed, refused where Kubernetes would accept it and then start nothing.
pub fn check(amounts: &Amounts) -> Result<(), String> {
    let (Some(kept), Some(most)) = (amounts.kept, amounts.most) else {
        return Err("Give both numbers for memory".to_string());
    };
    if kept < MIB || amounts.pods.is_some_and(|n| n < 1) || amounts.storage.is_some_and(|n| n < MIB) {
        return Err("Every limit must be more than 0".to_string());
    }
    if most < kept {
        return Err("What it may grow to cannot be less than what is kept for it".to_string());
    }
    Ok(())
}

fn quota_object(namespace: &str, amounts: &Amounts) -> serde_json::Value {
    let mebibytes = |bytes: i64| format!("{}Mi", bytes / MIB);
    let mut hard = BTreeMap::new();
    hard.extend(amounts.kept.map(|n| (KEPT, mebibytes(n))));
    hard.extend(amounts.most.map(|n| (MOST, mebibytes(n))));
    hard.extend(amounts.pods.map(|n| (PODS, n.to_string())));
    hard.extend(amounts.storage.map(|n| (STORAGE, mebibytes(n))));
    json!({
        "apiVersion": "v1", "kind": "ResourceQuota",
        "metadata": { "name": NAME, "namespace": namespace },
        "spec": { "hard": hard },
    })
}

fn range_object(namespace: &str) -> serde_json::Value {
    json!({
        "apiVersion": "v1", "kind": "LimitRange",
        "metadata": { "name": NAME, "namespace": namespace },
        "spec": { "limits": [{ "type": "Container", "defaultRequest": { "memory": DEFAULT_KEPT }, "default": { "memory": DEFAULT_MOST } }] },
    })
}

async fn ensure_namespace(client: &Client, namespace: &str) -> Result<(), String> {
    let api: Api<Namespace> = Api::all(client.clone());
    if within("read the namespace", GRANT, api.get_opt(namespace)).await?.is_some() {
        return Ok(());
    }
    // Without it a pod could take over its server, and with that every other project.
    let labels = BTreeMap::from([(POD_SECURITY.to_string(), "baseline".to_string())]);
    let new = Namespace { metadata: ObjectMeta { name: Some(namespace.to_string()), labels: Some(labels), ..Default::default() }, ..Default::default() };
    match api.create(&PostParams::default(), &new).await {
        Err(kube::Error::Api(status)) if status.code == 409 => Ok(()),
        other => other.map(|_| ()).map_err(|e| explain("create a namespace", GRANT, e)),
    }
}

/// Creates the namespace when it is missing. The limit range goes first: a quota refuses every
/// container that names no memory.
pub async fn set(client: &Client, namespace: &str, amounts: &Amounts) -> Result<(), String> {
    check(amounts)?;
    ensure_namespace(client, namespace).await?;
    let ranges: Api<LimitRange> = Api::namespaced(client.clone(), namespace);
    let quotas: Api<ResourceQuota> = Api::namespaced(client.clone(), namespace);
    let params = PatchParams::apply(MANAGER).force();
    let theirs = within("list limit ranges", GRANT, ranges.list(&Default::default())).await?;
    // With two of them, nobody can tell which default counts.
    if !theirs.iter().any(|r| name(r) != NAME && gives_memory(r)) {
        let pods = within("list pods", GRANT, Api::<Pod>::namespaced(client.clone(), namespace).list(&Default::default())).await?;
        let refused = refused(pods.iter());
        if !refused.is_empty() {
            return Err(format!("Give these a memory limit in their files first, or they could not start again: {}", refused.join(", ")));
        }
        within("set limits", GRANT, ranges.patch(NAME, &params, &Patch::Apply(range_object(namespace)))).await?;
    }
    within("set quotas", GRANT, quotas.patch(NAME, &params, &Patch::Apply(quota_object(namespace, amounts)))).await.map(|_| ())
}

fn gives_memory(range: &LimitRange) -> bool {
    let items = range.spec.iter().flat_map(|s| &s.limits);
    items.filter(|i| i.type_ == "Container").any(|i| i.default.as_ref().is_some_and(|d| d.contains_key("memory")))
}

/// Only what this app set.
pub async fn remove(client: &Client, namespace: &str) -> Result<(), String> {
    let gone = |result: kube::Result<()>| match result {
        Err(kube::Error::Api(status)) if status.code == 404 => Ok(()),
        other => other.map_err(|e| explain("remove the limits", GRANT, e)),
    };
    let quotas: Api<ResourceQuota> = Api::namespaced(client.clone(), namespace);
    gone(quotas.delete(NAME, &DeleteParams::default()).await.map(|_| ()))?;
    let ranges: Api<LimitRange> = Api::namespaced(client.clone(), namespace);
    gone(ranges.delete(NAME, &DeleteParams::default()).await.map(|_| ()))
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/sharing/limits.rs"]
mod tests;
