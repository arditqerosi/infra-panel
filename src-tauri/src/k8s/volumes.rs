//! Volumes: what claims there are, who uses them, how full they are, and what is stuck.
//! The panel deletes a claim only with a server that leaves or is gone, when the person asks for it.

use crate::db::DbPool;
use crate::k8s::quantity;
use crate::k8s::snapshot::{pod_workload_id, replicaset_owners, Inputs};
use crate::runtime::model::VolumeUsage;
use crate::server::history::days_until_full;
use chrono::Utc;
use k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim};
use k8s_openapi::api::storage::v1::StorageClass;
use kube::api::{DeleteParams, ListParams, Patch, PatchParams, PostParams, Preconditions};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

const DEFAULT_CLASS: &str = "storageclass.kubernetes.io/is-default-class";
const ANSWER_WITHIN: Duration = Duration::from_secs(15);

const HOUR: i64 = 60 * 60;
/// What the forecast looks back at, and a day to spare.
const KEEP_SECONDS: i64 = 8 * 24 * HOUR;
/// A volume fills up slowly; the forecast works with hours.
const RECORD_EVERY: i64 = 10 * 60;

#[derive(Debug, Clone, Default, Serialize)]
pub struct ClaimInfo {
    pub namespace: String,
    pub name: String,
    /// `Bound`, `Pending`, `Lost` or `Terminating`
    pub status: String,
    /// Why it is not in use yet, or not gone yet.
    pub reason: Option<String>,
    pub size: Option<i64>,
    pub class: Option<String>,
    pub access: Vec<String>,
    /// Workload ids.
    pub used_by: Vec<String>,
    pub used: Option<i64>,
    pub capacity: Option<i64>,
    /// A folder on the node: it is full when the node's disk is.
    pub on_node_disk: bool,
    pub days_until_full: Option<f64>,
    pub created_at: Option<String>,
}

/// A volume that no claim holds.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FreeVolume {
    pub name: String,
    pub status: String,
    pub reason: Option<String>,
    pub size: Option<i64>,
    pub class: Option<String>,
    /// `namespace/name` of the claim that had it.
    pub last_claim: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Volumes {
    pub claims: Vec<ClaimInfo>,
    pub free: Vec<FreeVolume>,
    /// What could not be read; the rest is still shown.
    pub errors: Vec<String>,
}

/// A volume that is a folder or disk of one node: it goes when the node goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalVolume {
    /// `namespace/name` of its claim, or the name of the volume itself.
    pub claim: String,
    pub size: Option<i64>,
    /// What made the claim, other than a StatefulSet: only that can replace it.
    pub managed_by: Option<String>,
}

/// A claim whose volume goes with its node, and what replaces it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LostClaim {
    /// Of the claim that is lost. One made later is never deleted.
    uid: String,
    volume: String,
    /// The volume was made for the claim, so it goes with it.
    delete_volume: bool,
    replacement: PersistentVolumeClaim,
}

/// The nodes that may use a volume, by the names that `kubernetes.io/hostname` allows.
pub(super) fn bound_to(volume: &PersistentVolume, host: &str) -> bool {
    let terms = volume.spec.as_ref().and_then(|s| s.node_affinity.as_ref()).and_then(|a| a.required.as_ref()).map(|r| &r.node_selector_terms);
    terms.into_iter().flatten().any(|term| {
        term.match_expressions.iter().flatten().any(|e| {
            e.key == "kubernetes.io/hostname" && e.operator == "In" && e.values.as_ref().is_some_and(|v| v.len() == 1 && v[0] == host)
        })
    })
}

fn told(e: kube::Error) -> String {
    format!("The volumes could not be read: {e}")
}

async fn volumes_of(client: &Client, node: &str) -> Result<Vec<PersistentVolume>, String> {
    let labels = Api::<k8s_openapi::api::core::v1::Node>::all(client.clone()).get(node).await.map_err(told)?.metadata.labels;
    let host = labels.and_then(|l| l.get("kubernetes.io/hostname").cloned()).unwrap_or_else(|| node.to_string());
    let volumes = Api::<PersistentVolume>::all(client.clone()).list(&ListParams::default()).await.map_err(told)?.items;
    Ok(volumes.into_iter().filter(|v| bound_to(v, &host)).collect())
}

/// The claim that holds a volume, when it is still the same one.
async fn claim_of(client: &Client, volume: &PersistentVolume) -> Result<Option<PersistentVolumeClaim>, String> {
    let Some(held) = volume.spec.as_ref().and_then(|s| s.claim_ref.as_ref()) else { return Ok(None) };
    let (Some(namespace), Some(name)) = (&held.namespace, &held.name) else { return Ok(None) };
    let claim = Api::<PersistentVolumeClaim>::namespaced(client.clone(), namespace).get_opt(name).await.map_err(told)?;
    Ok(claim.filter(|c| c.metadata.uid == held.uid))
}

fn managed_by(claim: &PersistentVolumeClaim) -> Option<String> {
    let owner = claim.metadata.owner_references.iter().flatten().find(|o| o.controller == Some(true) && o.kind != "StatefulSet")?;
    Some(format!("{} {}", owner.kind, owner.name))
}

pub async fn only_on(client: &Client, node: &str) -> Result<Vec<LocalVolume>, String> {
    let mut found = Vec::new();
    for volume in volumes_of(client, node).await? {
        let managed_by = claim_of(client, &volume).await?.as_ref().and_then(managed_by);
        found.push(LocalVolume { managed_by, ..local(&volume) });
    }
    Ok(found)
}

/// Of those on the node: the ones that a claim still holds.
pub async fn held_on(client: &Client, node: &str) -> Result<Vec<LocalVolume>, String> {
    let mut found = Vec::new();
    for volume in volumes_of(client, node).await? {
        if let Some(claim) = claim_of(client, &volume).await? {
            found.push(LocalVolume { managed_by: managed_by(&claim), ..local(&volume) });
        }
    }
    Ok(found)
}

/// Deletes these claims, as long as they hold a volume of the node. Returns those it deleted.
pub async fn give_up_claims(client: &Client, node: &str, names: &[String]) -> Result<Vec<String>, String> {
    let mut deleted = Vec::new();
    for volume in volumes_of(client, node).await? {
        let Some(claim) = claim_of(client, &volume).await?.filter(|_| names.contains(&local(&volume).claim)) else { continue };
        let (Some(namespace), Some(name)) = (claim.metadata.namespace, claim.metadata.name) else { continue };
        let only_this = DeleteParams { preconditions: Some(Preconditions { uid: claim.metadata.uid, resource_version: None }), ..Default::default() };
        Api::<PersistentVolumeClaim>::namespaced(client.clone(), &namespace)
            .delete(&name, &only_this)
            .await
            .map_err(|e| format!("The storage of {namespace}/{name} could not be given up: {e}"))?;
        deleted.push(format!("{namespace}/{name}"));
    }
    Ok(deleted)
}

/// From now on their files stay when their claims are given up.
pub async fn keep_volumes(client: &Client, node: &str) -> Result<(), String> {
    let volumes = Api::<PersistentVolume>::all(client.clone());
    for volume in volumes_of(client, node).await? {
        let (Some(name), Some("Delete")) = (&volume.metadata.name, volume.spec.as_ref().and_then(|s| s.persistent_volume_reclaim_policy.as_deref())) else { continue };
        let keep = Patch::Merge(serde_json::json!({ "spec": { "persistentVolumeReclaimPolicy": "Retain" } }));
        volumes.patch(name, &PatchParams::default(), &keep).await.map_err(|e| match &e {
            kube::Error::Api(status) if status.code == 403 => "This app may not keep the volumes of the server. deploy/panel-rbac.yaml has the optional role infra-panel-gone-servers for it.".to_string(),
            _ => format!("The volume {name} could not be kept, so nothing else was done: {e}"),
        })?;
    }
    Ok(())
}

/// What has to be known before the node goes, so that its apps can start again without it.
pub async fn lost_claims(client: &Client, node: &str) -> Result<Vec<LostClaim>, String> {
    let mut lost = Vec::new();
    for volume in volumes_of(client, node).await? {
        lost.extend(claim_of(client, &volume).await?.and_then(|claim| lost_claim(&volume, claim)));
    }
    Ok(lost)
}

/// The same claim without what ties it to the lost volume and its node.
fn lost_claim(volume: &PersistentVolume, mut claim: PersistentVolumeClaim) -> Option<LostClaim> {
    if managed_by(&claim).is_some() {
        return None;
    }
    let old = std::mem::take(&mut claim.metadata);
    let mut annotations = old.annotations.unwrap_or_default();
    annotations.retain(|key, _| !key.starts_with("pv.kubernetes.io/") && !key.starts_with("volume.kubernetes.io/") && !key.starts_with("volume.beta.kubernetes.io/"));
    claim.metadata.name = old.name;
    claim.metadata.namespace = old.namespace;
    claim.metadata.labels = old.labels;
    claim.metadata.owner_references = old.owner_references;
    claim.metadata.annotations = Some(annotations);
    claim.status = None;
    claim.spec.as_mut()?.volume_name = None;
    let delete_volume = volume.spec.as_ref().and_then(|s| s.persistent_volume_reclaim_policy.as_deref()) == Some("Delete");
    Some(LostClaim { uid: old.uid?, volume: volume.metadata.name.clone()?, delete_volume, replacement: claim })
}

impl LostClaim {
    pub fn is_same(&self, other: &Self) -> bool {
        self.uid == other.uid
    }

    pub fn name(&self) -> String {
        format!("{}/{}", self.replacement.metadata.namespace.as_deref().unwrap_or_default(), self.replacement.metadata.name.as_deref().unwrap_or_default())
    }

    /// Puts an empty claim in its place. Can be done again after it broke off anywhere.
    pub async fn replace(&self, client: &Client) -> Result<(), String> {
        let told = |e: kube::Error| format!("The storage of {} could not be replaced: {e}", self.name());
        let claims = Api::<PersistentVolumeClaim>::namespaced(client.clone(), self.replacement.metadata.namespace.as_deref().unwrap_or_default());
        let name = self.replacement.metadata.name.as_deref().unwrap_or_default();
        let only_this = |uid: &str| DeleteParams { preconditions: Some(Preconditions { uid: Some(uid.to_string()), resource_version: None }), ..Default::default() };
        let started = std::time::Instant::now();
        while let Some(now) = claims.get_opt(name).await.map_err(told)? {
            if now.metadata.uid.as_deref() != Some(&self.uid) {
                break;
            }
            if now.metadata.deletion_timestamp.is_none() {
                claims.delete(name, &only_this(&self.uid)).await.map_err(told)?;
            }
            if started.elapsed() > Duration::from_secs(120) {
                return Err(format!("The storage of {} is still in use, so it could not be replaced.", self.name()));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        match claims.create(&PostParams::default(), &self.replacement).await {
            Ok(_) => {}
            // Its StatefulSet was faster.
            Err(kube::Error::Api(status)) if status.code == 409 => {}
            Err(e) => return Err(told(e)),
        }
        // Nobody can clean a folder on a server that is gone, so the volume would stay for ever.
        let volumes = Api::<PersistentVolume>::all(client.clone());
        let old = volumes.get_opt(&self.volume).await.map_err(told)?;
        let still_its = |v: &PersistentVolume| v.spec.as_ref().and_then(|s| s.claim_ref.as_ref()).and_then(|c| c.uid.as_deref()) == Some(&self.uid);
        if self.delete_volume && old.as_ref().is_some_and(still_its) {
            match volumes.delete(&self.volume, &DeleteParams::default()).await {
                Err(kube::Error::Api(status)) if status.code == 404 => {}
                result => result.map(|_| ()).map_err(told)?,
            }
        }
        Ok(())
    }
}

fn local(volume: &PersistentVolume) -> LocalVolume {
    let spec = volume.spec.as_ref();
    let claim = spec.and_then(|s| s.claim_ref.as_ref()).map(|c| format!("{}/{}", c.namespace.as_deref().unwrap_or_default(), c.name.as_deref().unwrap_or_default()));
    LocalVolume { claim: claim.unwrap_or_else(|| volume.metadata.name.clone().unwrap_or_default()), size: size(spec.and_then(|s| s.capacity.as_ref())), managed_by: None }
}

fn size(quantities: Option<&std::collections::BTreeMap<String, k8s_openapi::apimachinery::pkg::api::resource::Quantity>>) -> Option<i64> {
    quantities?.get("storage").and_then(|q| quantity::bytes(&q.0))
}

/// Workloads by the claim that their pods mount.
fn users(inputs: &Inputs) -> HashMap<(String, String), BTreeSet<String>> {
    let owners = replicaset_owners(&inputs.replicasets);
    let mut users: HashMap<(String, String), BTreeSet<String>> = HashMap::new();
    for pod in &inputs.pods {
        // A pod that ended keeps its volumes in its description only.
        let ended = pod.status.as_ref().and_then(|s| s.phase.as_deref()).is_some_and(|p| p == "Succeeded" || p == "Failed");
        if ended {
            continue;
        }
        for volume in pod.spec.iter().flat_map(|s| s.volumes.iter().flatten()) {
            let claim = match (&volume.persistent_volume_claim, &volume.ephemeral) {
                (Some(claim), _) => claim.claim_name.clone(),
                (None, Some(_)) => format!("{}-{}", pod.metadata.name.as_deref().unwrap_or_default(), volume.name),
                _ => continue,
            };
            let namespace = pod.metadata.namespace.clone().unwrap_or_default();
            users.entry((namespace, claim)).or_default().insert(pod_workload_id(pod, &owners));
        }
    }
    users
}

/// Why a claim has no volume.
fn pending(claim: &PersistentVolumeClaim, classes: Option<&[StorageClass]>, used: bool, inputs: &Inputs) -> Option<String> {
    let class = claim.spec.as_ref().and_then(|s| s.storage_class_name.as_deref());
    if let Some(classes) = classes {
        let found = match class {
            // An empty name asks for a volume that somebody made by hand.
            Some("") => return Some("Waits for a volume made by hand that fits".to_string()),
            Some(name) => {
                let found = classes.iter().find(|c| c.metadata.name.as_deref() == Some(name));
                if found.is_none() {
                    return Some(format!("The storage class {name} does not exist"));
                }
                found
            }
            None => {
                let default = classes.iter().find(|c| {
                    c.metadata.annotations.as_ref().and_then(|a| a.get(DEFAULT_CLASS)).is_some_and(|v| v == "true")
                });
                if default.is_none() {
                    return Some("It names no storage class, and the cluster has no default one".to_string());
                }
                default
            }
        };
        let waits = found.and_then(|c| c.volume_binding_mode.as_deref()) == Some("WaitForFirstConsumer");
        if waits && !used {
            return Some("Gets its volume when the first pod uses it".to_string());
        }
    }
    let about = |event: &&std::sync::Arc<k8s_openapi::api::core::v1::Event>| {
        let object = &event.involved_object;
        object.kind.as_deref() == Some("PersistentVolumeClaim")
            && object.name == claim.metadata.name
            && object.namespace == claim.metadata.namespace
    };
    let at = |event: &std::sync::Arc<k8s_openapi::api::core::v1::Event>| {
        event.last_timestamp.as_ref().map(|t| t.0.to_string()).or(event.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()))
    };
    inputs.events.iter().filter(about).max_by_key(|e| at(e)).and_then(|e| e.message.clone())
}

fn build(
    claims: Vec<PersistentVolumeClaim>,
    volumes: Vec<PersistentVolume>,
    classes: Option<&[StorageClass]>,
    namespaces: Option<&[String]>,
    inputs: &Inputs,
    usage: &[VolumeUsage],
) -> (Vec<ClaimInfo>, Vec<FreeVolume>) {
    let wanted = |namespace: &str| namespaces.is_none_or(|list| list.iter().any(|n| n == namespace));
    let users = users(inputs);
    let by_name: HashMap<&str, &PersistentVolume> =
        volumes.iter().filter_map(|v| Some((v.metadata.name.as_deref()?, v))).collect();
    let mut infos: Vec<ClaimInfo> = claims
        .iter()
        .filter(|c| wanted(c.metadata.namespace.as_deref().unwrap_or_default()))
        .map(|claim| {
            let namespace = claim.metadata.namespace.clone().unwrap_or_default();
            let name = claim.metadata.name.clone().unwrap_or_default();
            let (spec, status) = (claim.spec.as_ref(), claim.status.as_ref());
            let used_by: Vec<String> =
                users.get(&(namespace.clone(), name.clone())).into_iter().flatten().cloned().collect();
            let phase = status.and_then(|s| s.phase.clone()).unwrap_or_else(|| "Pending".to_string());
            let (phase, reason) = if claim.metadata.deletion_timestamp.is_some() {
                let why = if used_by.is_empty() { "Is being deleted" } else { "Is deleted once nothing uses it any more" };
                ("Terminating".to_string(), Some(why.to_string()))
            } else {
                let reason = match phase.as_str() {
                    "Pending" => pending(claim, classes, !used_by.is_empty(), inputs),
                    "Lost" => Some("Its volume is gone".to_string()),
                    _ => None,
                };
                (phase, reason)
            };
            let volume = spec.and_then(|s| s.volume_name.as_deref()).and_then(|v| by_name.get(v)).and_then(|v| v.spec.as_ref());
            let measured = usage.iter().find(|u| u.namespace == namespace && u.claim == name);
            let on_node_disk = volume.is_some_and(|v| v.host_path.is_some()) || measured.is_some_and(|m| m.on_node_disk);
            let measured = measured.filter(|_| !on_node_disk);
            ClaimInfo {
                status: phase,
                reason,
                size: size(status.and_then(|s| s.capacity.as_ref()))
                    .or(size(spec.and_then(|s| s.resources.as_ref()).and_then(|r| r.requests.as_ref()))),
                class: spec.and_then(|s| s.storage_class_name.clone()).filter(|c| !c.is_empty()),
                access: spec.and_then(|s| s.access_modes.clone()).unwrap_or_default(),
                used_by,
                used: measured.map(|m| m.used),
                capacity: measured.map(|m| m.capacity),
                on_node_disk,
                days_until_full: None,
                created_at: claim.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()),
                namespace,
                name,
            }
        })
        .collect();
    infos.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));

    let mut free: Vec<FreeVolume> = volumes
        .iter()
        .filter_map(|volume| {
            let (spec, status) = (volume.spec.as_ref()?, volume.status.as_ref());
            let phase = status.and_then(|s| s.phase.clone()).unwrap_or_default();
            if phase == "Bound" {
                return None;
            }
            let claim = spec.claim_ref.as_ref();
            if claim.is_some_and(|c| !wanted(c.namespace.as_deref().unwrap_or_default())) {
                return None;
            }
            let message = status.and_then(|s| s.message.clone()).filter(|m| !m.is_empty());
            let reason = match phase.as_str() {
                "Released" if spec.persistent_volume_reclaim_policy.as_deref() == Some("Retain") => {
                    Some("Its claim is gone. It keeps its data until someone removes it by hand (policy Retain).".to_string())
                }
                "Released" => message.or(Some("Its claim is gone, and the storage has not removed it yet".to_string())),
                "Available" => Some("Waits for a claim that fits".to_string()),
                _ => message,
            };
            Some(FreeVolume {
                name: volume.metadata.name.clone().unwrap_or_default(),
                status: phase,
                reason,
                size: size(spec.capacity.as_ref()),
                class: spec.storage_class_name.clone().filter(|c| !c.is_empty()),
                last_claim: claim.map(|c| format!("{}/{}", c.namespace.as_deref().unwrap_or_default(), c.name.as_deref().unwrap_or_default())),
                created_at: volume.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()),
            })
        })
        .collect();
    free.sort_by(|a, b| a.name.cmp(&b.name));
    (infos, free)
}

async fn all<K>(client: &Client, what: &str) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    tokio::time::timeout(ANSWER_WITHIN, Api::<K>::all(client.clone()).list(&ListParams::default()))
        .await
        .map_err(|_| format!("{what}: no answer in {} s", ANSWER_WITHIN.as_secs()))?
        .map(|list| list.items)
        .map_err(|e| format!("{what}: {e}"))
}

pub async fn list(
    client: &Client,
    namespaces: Option<&[String]>,
    inputs: &Inputs,
    usage: &[VolumeUsage],
) -> Result<Volumes, String> {
    let (claims, volumes, classes) = tokio::join!(
        all::<PersistentVolumeClaim>(client, "claims"),
        all::<PersistentVolume>(client, "volumes"),
        all::<StorageClass>(client, "storage classes"),
    );
    let mut errors = Vec::new();
    let volumes = volumes.unwrap_or_else(|e| {
        errors.push(e);
        Vec::new()
    });
    let classes = classes.map_err(|e| errors.push(e)).ok();
    let (claims, free) = build(claims?, volumes, classes.as_deref(), namespaces, inputs, usage);
    Ok(Volumes { claims, free, errors })
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS volume_metrics (
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            namespace TEXT NOT NULL,
            claim TEXT NOT NULL,
            at INTEGER NOT NULL,
            used REAL NOT NULL,
            PRIMARY KEY (cluster_id, namespace, claim, at)
        ) WITHOUT ROWID",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub fn percent(usage: &VolumeUsage) -> Option<f64> {
    (usage.capacity > 0 && !usage.on_node_disk).then(|| (usage.used as f64 * 100.0 / usage.capacity as f64).clamp(0.0, 100.0))
}

/// Kept once in `RECORD_EVERY`, whatever the pace of the looks. A failed write is no reason to stop watching.
pub async fn record(pool: &DbPool, cluster_id: &str, usage: &[VolumeUsage]) {
    let at = Utc::now().timestamp() / RECORD_EVERY * RECORD_EVERY;
    for volume in usage {
        let Some(used) = percent(volume) else { continue };
        let _ = sqlx::query("INSERT OR REPLACE INTO volume_metrics (cluster_id, namespace, claim, at, used) VALUES (?, ?, ?, ?, ?)")
            .bind(cluster_id)
            .bind(&volume.namespace)
            .bind(&volume.claim)
            .bind(at)
            .bind(used)
            .execute(pool)
            .await;
    }
}

pub async fn forget_old(pool: &DbPool) {
    let _ = sqlx::query("DELETE FROM volume_metrics WHERE at < ?")
        .bind(Utc::now().timestamp() - KEEP_SECONDS)
        .execute(pool)
        .await;
}

/// Fills in when each volume is full, from what the background look recorded.
pub async fn forecast(pool: &DbPool, cluster_id: &str, claims: &mut [ClaimInfo]) -> Result<(), String> {
    for claim in claims.iter_mut().filter(|c| c.used.is_some()) {
        let points: Vec<(f64, f64)> = sqlx::query_as(
            "SELECT CAST(at / ?1 * ?1 AS REAL), AVG(used) FROM volume_metrics
             WHERE cluster_id = ?2 AND namespace = ?3 AND claim = ?4 GROUP BY 1 ORDER BY 1",
        )
        .bind(HOUR)
        .bind(cluster_id)
        .bind(&claim.namespace)
        .bind(&claim.name)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
        claim.days_until_full = days_until_full(&points);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/volumes.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/feature/k8s/volumes.rs"]
mod feature_tests;
