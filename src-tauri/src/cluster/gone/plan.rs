//! What is known about a server that does not answer. It changes nothing.

use super::free::is_freed;
use crate::backup::cluster::{newest_backups, workload};
use crate::cluster::new_copies::renewable;
use crate::cluster::service::ClusterConn;
use crate::cluster::setup::repository::{self as setups, Status};
use crate::cluster::setup::{gone_removal, GoneRemoval};
use crate::db::DbPool;
use crate::error::map_err;
use crate::k8s::outage::points_to;
use crate::k8s::volumes::{held_on, LocalVolume};
use crate::server::model::Server;
use crate::server::service;
use chrono::{DateTime, Utc};
use k8s_openapi::api::core::v1::{Node, Pod};
use kube::api::ListParams;
use kube::Api;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Until then Kubernetes itself still waits for the server.
const PATIENCE_MINUTES: i64 = 5;
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize)]
pub struct GoneVolume {
    #[serde(flatten)]
    pub volume: LocalVolume,
    /// When the newest backup of its app was made.
    pub backup: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct GonePlan {
    /// RFC 3339
    pub since: Option<String>,
    /// Why nothing can be done now.
    pub refused: Option<String>,
    /// Pods that Kubernetes does not start elsewhere before the server is given up.
    pub stuck: Vec<String>,
    /// Data that is only there and that an app still waits for.
    pub volumes: Vec<GoneVolume>,
    /// Claims of databases that go on with their other copies. They get a new copy.
    pub copied: Vec<String>,
    /// Domains that point only there.
    pub domains: Vec<String>,
    pub domains_error: Option<String>,
    /// It was given up already.
    pub freed: bool,
    /// `None`: this app did not make the cluster, so it cannot take the server out of it.
    pub removal: Option<GoneRemoval>,
}

/// Since when a node does not answer. `Err` when it does.
fn away_since(node: &Node) -> Result<Option<DateTime<Utc>>, String> {
    let ready = node.status.iter().flat_map(|s| s.conditions.iter().flatten()).find(|c| c.type_ == "Ready");
    match ready {
        Some(ready) if ready.status == "True" => Err("This server answers the cluster again. Nothing has to be done.".to_string()),
        Some(ready) => Ok(ready.last_transition_time.as_ref().and_then(|t| DateTime::parse_from_rfc3339(&t.0.to_string()).ok()).map(|at| at.to_utc())),
        None => Ok(None),
    }
}

fn too_early(since: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<String> {
    let minutes = (now - since?).num_minutes();
    (minutes < PATIENCE_MINUTES).then(|| format!("It has been away for {minutes} minutes. Kubernetes waits {PATIENCE_MINUTES} minutes for it to come back, and so does this app."))
}

/// A dead server never answers. One that does still runs, and so may its databases.
async fn answers(server: &Server) -> bool {
    let signs_in = async { matches!(tokio::time::timeout(ANSWER_WITHIN, service::ssh_session_long_lived(server)).await, Ok(Ok(_))) };
    let listens = async {
        let connect = tokio::net::TcpStream::connect((server.host.as_str(), server.port as u16));
        server.jump_server_id.is_none() && matches!(tokio::time::timeout(ANSWER_WITHIN, connect).await, Ok(Ok(_)))
    };
    let (signs_in, listens) = tokio::join!(signs_in, listens);
    signs_in || listens
}

pub(crate) fn claims_of(pod: &Pod) -> impl Iterator<Item = String> + '_ {
    let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
    pod.spec.iter().flat_map(|s| s.volumes.iter().flatten()).filter_map(|v| v.persistent_volume_claim.as_ref()).map(move |c| format!("{namespace}/{}", c.claim_name))
}

/// Deployments get new pods elsewhere by themselves, unless their data is on the dead server.
/// Pods of a StatefulSet wait, because the old one could still be writing.
fn stuck(pods: &[Pod], tied: &BTreeSet<&str>) -> Vec<String> {
    let waits = |pod: &&Pod| {
        let over = matches!(pod.status.as_ref().and_then(|s| s.phase.as_deref()), Some("Succeeded" | "Failed"));
        let owner = pod.metadata.owner_references.iter().flatten().find(|o| o.controller == Some(true)).map(|o| o.kind.as_str());
        !over && (owner == Some("StatefulSet") || (!matches!(owner, None | Some("Node" | "DaemonSet")) && claims_of(pod).any(|c| tied.contains(c.as_str()))))
    };
    let name = |pod: &Pod| format!("{}/{}", pod.metadata.namespace.as_deref().unwrap_or_default(), pod.metadata.name.as_deref().unwrap_or_default());
    pods.iter().filter(waits).map(name).collect::<BTreeSet<_>>().into_iter().collect()
}

/// By claim, from the pods that use it.
fn backups_of(pods: &[Pod], newest: &BTreeMap<String, DateTime<Utc>>) -> BTreeMap<String, DateTime<Utc>> {
    let mut of_claim = BTreeMap::new();
    for pod in pods {
        let service = format!("{}.{}", pod.metadata.namespace.as_deref().unwrap_or_default(), workload(pod));
        // A database next to another one of the same name has its container added.
        let own = newest.iter().filter(|(s, _)| **s == service || s.starts_with(&format!("{service}.")));
        let Some(at) = own.map(|(_, at)| *at).max() else { continue };
        for claim in claims_of(pod) {
            let known = of_claim.entry(claim).or_insert(at);
            *known = at.max(*known);
        }
    }
    of_claim
}

pub(super) async fn node_of(conn: &ClusterConn, node: &str) -> Result<Node, String> {
    Api::<Node>::all(conn.client.clone()).get_opt(node).await.map_err(map_err)?.ok_or_else(|| "This node is no longer in the cluster".to_string())
}

pub(super) async fn plan(pool: &DbPool, conn: &ClusterConn, backups: &Path, node: &str) -> Result<GonePlan, String> {
    let nodes: Vec<Arc<Node>> = Api::<Node>::all(conn.client.clone()).list(&ListParams::default()).await.map_err(map_err)?.items.into_iter().map(Arc::new).collect();
    let this = nodes.iter().find(|n| n.metadata.name.as_deref() == Some(node)).ok_or("This node is no longer in the cluster")?;
    let since = away_since(this);
    let pods = async {
        // Their new pods are on no node yet, and those of a dead node can be gone already.
        Api::<Pod>::all(conn.client.clone()).list(&ListParams::default()).await.map(|l| l.items).map_err(map_err)
    };
    let (points, pods, volumes, newest) = tokio::join!(points_to(pool, conn, &nodes, node), pods, held_on(&conn.client, node), newest_backups(pool, backups, &conn.cluster.id));
    let (server, domains) = points;
    let (pods, volumes, newest) = (pods?, volumes?, newest?.0);
    let refused = match &since {
        Err(back) => Some(back.clone()),
        Ok(since) => match &server {
            Some(server) if answers(server).await => Some(format!(
                "{} still answers this app over SSH, so it runs. Its apps may be writing, and starting them twice can destroy their data. Look at k3s there, or switch the server off at the provider first.",
                server.name
            )),
            _ => too_early(*since, Utc::now()),
        },
    };
    let removal = match setups::find(pool, &conn.cluster.id).await?.filter(|setup| setup.status == Status::Done) {
        Some(setup) => gone_removal(conn, &setup, node).await?.map(|(_, removal)| removal),
        None => None,
    };
    let copied = renewable(&conn.client, node, &volumes, &pods).await?;
    let tied: BTreeSet<&str> = volumes.iter().map(|v| v.claim.as_str()).collect();
    let here: Vec<Pod> = pods.iter().filter(|p| p.spec.as_ref().and_then(|s| s.node_name.as_deref()) == Some(node)).cloned().collect();
    let saved = backups_of(&pods, &newest);
    let (domains, domains_error) = match domains {
        Ok(domains) => (domains, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    let stuck = if since.is_ok() { stuck(&here, &tied) } else { Vec::new() };
    Ok(GonePlan {
        since: since.ok().flatten().map(|at| at.to_rfc3339()),
        refused,
        stuck,
        volumes: volumes.iter().filter(|v| !copied.contains(&v.claim)).map(|v| GoneVolume { backup: saved.get(&v.claim).copied(), volume: v.clone() }).collect(),
        copied,
        domains,
        domains_error,
        freed: is_freed(this),
        removal,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/gone/plan.rs"]
mod tests;
