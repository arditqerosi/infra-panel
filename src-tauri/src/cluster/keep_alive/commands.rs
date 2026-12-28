//! Gathers what the guide needs. It changes nothing.

use super::lines::{self, Old};
use super::source::{self, Source};
use crate::backup::cluster::{ask, find, workload, Target};
use crate::backup::commands::copies_folder;
use crate::backup::engines::Kind;
use crate::cluster::service::{ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::k8s::copying::{self, Copied};
use crate::k8s::quantity;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::{Container, Node, PersistentVolumeClaim, Pod, Service};
use k8s_openapi::api::networking::v1::NetworkPolicy;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::ListParams;
use kube::{Api, Client};
use serde::Serialize;
use std::path::Path;
use tauri::{AppHandle, State};

/// What Longhorn wants of each server. A server with 4 GB shows a little less.
const STORAGE_CPU: i64 = 4000;
const STORAGE_MEMORY: i64 = 3_600_000_000;
const POSTGRES_PORT: i32 = 5432;

#[derive(Debug, Serialize)]
pub struct Operator {
    pub namespace: String,
    pub copies: i32,
}

#[derive(Debug, Serialize)]
pub struct PostgresSteps {
    pub problems: Vec<String>,
    pub changes: Vec<String>,
    pub notes: Vec<String>,
    /// `None` = not there.
    pub operator: Option<Operator>,
    pub install: String,
    /// Makes a second copy of an operator that has one.
    pub scale: String,
    pub lines: String,
    /// Where the apps find the new database.
    pub host: String,
    pub secret: String,
    /// The new database, once it is there.
    pub now: Option<Copied>,
}

#[derive(Debug, Serialize)]
pub struct KeepAlive {
    pub name: String,
    pub claims: Vec<String>,
    /// `None` when this app knows no database in it.
    pub kind: Option<Kind>,
    /// The newest backup.
    pub backup: Option<String>,
    pub schedule: Option<String>,
    /// Servers that apps may start on.
    pub servers: usize,
    /// Servers that are too small for storage that copies itself.
    pub small: Vec<String>,
    pub postgres: Option<PostgresSteps>,
    /// Why there are no steps although it is PostgreSQL.
    pub postgres_error: Option<String>,
}

/// `namespace` and `name` in the key of a finding: `data:StatefulSet:shop/db`.
fn of_key(key: &str) -> Option<(&str, &str)> {
    key.splitn(3, ':').nth(2)?.split_once('/')
}

fn open(node: &Node) -> bool {
    let blocked = node.spec.as_ref().is_some_and(|s| s.unschedulable == Some(true) || s.taints.iter().flatten().any(|t| t.effect != "PreferNoSchedule"));
    let ready = node.status.iter().flat_map(|s| s.conditions.iter().flatten()).any(|c| c.type_ == "Ready" && c.status == "True");
    ready && !blocked
}

fn too_small(node: &Node) -> bool {
    let has = |key: &str, read: fn(&str) -> Option<i64>| node.status.as_ref().and_then(|s| s.capacity.as_ref()?.get(key)).and_then(|q| read(&q.0)).unwrap_or_default();
    has("cpu", quantity::cpu_millis) < STORAGE_CPU || has("memory", quantity::bytes) < STORAGE_MEMORY
}

/// The service that leads to the pod, best one with an address of its own.
fn in_front<'a>(services: &'a [Service], pod: &Pod) -> Option<(&'a str, i32)> {
    let labels = pod.metadata.labels.as_ref()?;
    let port = |service: &Service| {
        let ports = service.spec.as_ref()?.ports.as_ref()?;
        let to_postgres = |p: &&k8s_openapi::api::core::v1::ServicePort| match &p.target_port {
            Some(IntOrString::Int(target)) => *target == POSTGRES_PORT,
            // A port with a name: only its own number is known.
            _ => p.port == POSTGRES_PORT || ports.len() == 1,
        };
        ports.iter().find(to_postgres).map(|p| p.port)
    };
    let leads_here = services.iter().filter(|s| {
        let selector = s.spec.as_ref().and_then(|s| s.selector.as_ref());
        selector.is_some_and(|wanted| !wanted.is_empty() && wanted.iter().all(|(k, v)| labels.get(k) == Some(v)))
    });
    let mut found: Vec<(bool, &str, i32)> = leads_here
        .filter_map(|s| Some((s.spec.as_ref()?.cluster_ip.as_deref() == Some("None"), s.metadata.name.as_deref()?, port(s)?)))
        .collect();
    found.sort();
    found.first().map(|(_, name, port)| (*name, *port))
}

/// Where the password comes from. The secret itself is not read.
fn password_from(container: &Container) -> Option<(&str, &str)> {
    let variable = container.env.iter().flatten().find(|e| e.name == "POSTGRES_PASSWORD")?;
    let secret = variable.value_from.as_ref()?.secret_key_ref.as_ref()?;
    Some((&secret.name, &secret.key))
}

async fn list<K>(api: Api<K>) -> Result<Vec<K>, String>
where
    K: Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    Ok(api.list(&ListParams::default()).await.map_err(map_err)?.items)
}

async fn operator(client: &Client) -> Result<Option<Operator>, String> {
    let labelled = ListParams::default().labels("app.kubernetes.io/name=cloudnative-pg");
    let found = Api::<Deployment>::all(client.clone()).list(&labelled).await.map_err(map_err)?.items;
    Ok(found.into_iter().next().map(|d| Operator { namespace: d.metadata.namespace.unwrap_or_default(), copies: d.spec.replicas.unwrap_or(1) }))
}

async fn postgres(client: &Client, namespace: &str, name: &str, target: &Target, pods: &[Pod], claim: Option<&PersistentVolumeClaim>) -> Result<PostgresSteps, String> {
    let pod = pods.iter().find(|p| p.metadata.name.as_deref() == Some(target.pod())).ok_or("Its pod is gone. Check again.")?;
    let container = pod.spec.iter().flat_map(|s| &s.containers).find(|c| c.name == target.database.container).ok_or("Its container is gone. Check again.")?;
    let script = format!("{}{}", Kind::Postgres.engine().login(), source::ASK);
    let (told, services, operator, policies) = tokio::join!(
        ask(client, target, &script),
        list(Api::<Service>::namespaced(client.clone(), namespace)),
        operator(client),
        list(Api::<NetworkPolicy>::namespaced(client.clone(), namespace)),
    );
    let (source, services, operator): (Source, _, _) = (source::read(&told?)?, services?, operator?);
    let spec = claim.and_then(|c| c.spec.as_ref());
    let old = Old {
        namespace,
        workload: name,
        source: &source,
        host: in_front(&services, pod),
        password: password_from(container),
        size: spec.and_then(|s| s.resources.as_ref()?.requests.as_ref()?.get("storage")).and_then(|q| quantity::bytes(&q.0)),
        class: spec.and_then(|s| s.storage_class_name.as_deref()),
    };
    let new = lines::name_for(name);
    let guarded = "The namespace has network policies. Between the copies the ports 5432 and 8000 must be open, and from the operator too.";
    Ok(PostgresSteps {
        problems: lines::problems(&old),
        changes: lines::changes(&source),
        notes: policies.is_ok_and(|p| !p.is_empty()).then(|| guarded.to_string()).into_iter().collect(),
        now: if operator.is_some() { copying::database(client, namespace, &new, pods).await? } else { None },
        operator,
        install: lines::install(),
        scale: lines::scale(),
        lines: lines::cluster(&old),
        host: format!("{new}-rw.{namespace}.svc"),
        secret: lines::new_secret(&source, &new),
    })
}

pub(super) async fn guide(pool: &DbPool, conn: &ClusterConn, backups: &Path, key: &str) -> Result<KeepAlive, String> {
    let (namespace, name) = of_key(key).ok_or("Not a workload")?;
    if conn.cluster.namespace_list().is_some_and(|all| !all.iter().any(|n| n == namespace)) {
        return Err(format!("{namespace} is not one of the namespaces of this cluster here"));
    }
    let client = &conn.client;
    let only = [namespace.to_string()];
    let (pods, nodes, claims, look, saved) = tokio::join!(
        list(Api::<Pod>::namespaced(client.clone(), namespace)),
        list(Api::<Node>::all(client.clone())),
        list(Api::<PersistentVolumeClaim>::namespaced(client.clone(), namespace)),
        find(client, Some(&only)),
        crate::backup::cluster::newest_backups(pool, backups, &conn.cluster.id),
    );
    let (pods, nodes, all_claims, look, (newest, settings)) = (pods?, nodes?, claims?, look?, saved?);
    let own = pods.iter().filter(|p| workload(p) == name).flat_map(|p| p.spec.iter().flat_map(|s| s.volumes.iter().flatten()));
    let mut claims: Vec<String> = own.filter_map(|v| Some(v.persistent_volume_claim.as_ref()?.claim_name.clone())).collect();
    claims.sort();
    claims.dedup();
    let service = format!("{namespace}.{name}");
    let target = look.targets.iter().find(|t| t.database.service == service || t.database.service.starts_with(&format!("{service}.")));
    let steps = match target.filter(|t| t.database.kind == Kind::Postgres) {
        Some(target) => {
            let claim = all_claims.iter().find(|c| c.metadata.name.as_ref().is_some_and(|name| claims.first() == Some(name)));
            Some(postgres(client, namespace, name, target, &pods, claim).await)
        }
        None => None,
    };
    let (postgres, postgres_error) = match steps {
        Some(Ok(steps)) => (Some(steps), None),
        Some(Err(why)) => (None, Some(why)),
        None => (None, None),
    };
    let machines: Vec<&Node> = nodes.iter().filter(|n| open(n)).collect();
    Ok(KeepAlive {
        name: format!("{namespace}/{name}"),
        claims: claims.into_iter().map(|c| format!("{namespace}/{c}")).collect(),
        kind: target.map(|t| t.database.kind),
        backup: newest.iter().filter(|(s, _)| **s == service || s.starts_with(&format!("{service}."))).map(|(_, at)| *at).max().map(|at| at.to_rfc3339()),
        schedule: settings.schedule,
        servers: machines.len(),
        small: machines.iter().filter(|n| too_small(n)).filter_map(|n| n.metadata.name.clone()).collect(),
        postgres,
        postgres_error,
    })
}

#[tauri::command]
pub async fn keep_alive_guide(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, key: String) -> CmdResult<KeepAlive> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    guide(pool.inner(), &conn, &copies_folder(&app), &key).await
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/keep_alive/commands.rs"]
mod tests;
