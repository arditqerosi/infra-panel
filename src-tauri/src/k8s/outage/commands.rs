//! What the screens and the watch in the background call.

use super::aside;
use super::domains;
use super::facts::{self, Backups};
use super::judge::{judge, Report};
use crate::backup::cluster::newest_backups;
use crate::backup::state;
use crate::cluster::access;
use crate::cluster::setup::repository as setups;
use crate::cluster::service::{ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::config;
use crate::k8s::copying;
use crate::k8s::snapshot::Inputs;
use crate::k8s::watch::SharedWatchManager;
use crate::runtime::kube::KubeRuntime;
use crate::server::model::Server;
use k8s_openapi::api::core::v1::{Node, PersistentVolume, Service};
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use kube::api::ListParams;
use kube::{Api, Client};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, State};

const ANSWER_WITHIN: Duration = Duration::from_secs(20);

async fn all<K>(client: &Client) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    let list = tokio::time::timeout(ANSWER_WITHIN, async { Api::<K>::all(client.clone()).list(&ListParams::default()).await });
    match list.await {
        Err(_) => Err(format!("no answer in {} s", ANSWER_WITHIN.as_secs())),
        Ok(Err(kube::Error::Api(status))) if status.code == 403 => Err("this app may not read it. deploy/panel-rbac.yaml has the right for it".to_string()),
        Ok(list) => list.map(|l| l.items).map_err(|e| e.to_string()),
    }
}

pub(crate) async fn look(pool: &DbPool, conn: &ClusterConn, inputs: &Inputs, errors: Vec<String>, backups: &Path) -> Result<Report, String> {
    if inputs.nodes.is_empty() {
        return Err("The nodes of the cluster cannot be read, so nothing can be said about them.".to_string());
    }
    let namespaces = conn.cluster.namespace_list();
    let (volumes, services, budgets, ingresses, (of_address, of_server), saved) = tokio::join!(
        all::<PersistentVolume>(&conn.client),
        all::<Service>(&conn.client),
        all::<PodDisruptionBudget>(&conn.client),
        config::ingresses(&conn.client, namespaces.as_deref()),
        domains::known(pool, &conn.cluster.id, &inputs.nodes),
        newest_backups(pool, backups, &conn.cluster.id),
    );
    let (copied, no_copies) = copying::copied(&conn.client, inputs, volumes.as_deref().unwrap_or_default()).await;
    let mut facts = facts::read(inputs, namespaces.as_deref(), volumes, services, budgets, copied);
    facts.not_known.extend(no_copies);
    facts.not_known.extend(errors);
    match ingresses {
        Ok(ingresses) => facts.domains = domains::look_up(ingresses.into_iter().flat_map(|i| i.hosts).collect(), &of_address).await,
        Err(why) => facts.not_known.push(format!("Domains: {why}")),
    }
    match saved {
        Ok((newest, settings)) => facts.backups = Backups { newest, copied: settings.copy_to.is_some(), schedule: settings.schedule },
        Err(why) => facts.not_known.push(format!("Backups: {why}")),
    }
    if setups::find(pool, &conn.cluster.id).await?.is_some_and(|setup| setup.status == setups::Status::Done) {
        facts.own_state = Some(state::newest(backups, &conn.cluster.id).await);
    }
    if conn.cluster.server_id.is_some() {
        if let [only] = access::ways_in(pool, &conn.cluster).await?.as_slice() {
            facts.way_in = of_server.get(&only.id).cloned();
        }
    }
    Ok(judge(&facts, &aside::all(pool, &conn.cluster.id).await?, chrono::Utc::now()))
}

/// The saved server behind a node, and the domains that point only to that node.
pub(crate) async fn points_to(pool: &DbPool, conn: &ClusterConn, nodes: &[Arc<Node>], node: &str) -> (Option<Server>, Result<Vec<String>, String>) {
    let namespaces = conn.cluster.namespace_list();
    let (ingresses, (of_address, of_server)) =
        tokio::join!(config::ingresses(&conn.client, namespaces.as_deref()), domains::known(pool, &conn.cluster.id, nodes));
    let server = match of_server.iter().find(|(_, name)| *name == node) {
        Some((id, _)) => crate::server::service::find(pool, id).await.ok(),
        None => None,
    };
    let only_here = |d: &domains::Domain| d.nodes.as_ref().is_some_and(|n| n.len() == 1 && n.contains(node));
    let found = match ingresses {
        Ok(ingresses) => Ok(domains::look_up(ingresses.into_iter().flat_map(|i| i.hosts).collect(), &of_address).await),
        Err(why) => Err(why),
    };
    (server, found.map(|all| all.into_iter().filter(only_here).map(|d| d.host).collect()))
}

/// The list of clusters asks too, so a cluster that is not open is read once and not watched.
#[tauri::command]
pub async fn cluster_outage(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, watches: State<'_, SharedWatchManager>, cluster_id: String) -> CmdResult<Report> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let (inputs, errors) = match watches.get(&cluster_id).await {
        Some(watch) => (watch.inputs(), watch.snapshot().errors),
        None => KubeRuntime { client: conn.client.clone(), namespaces: conn.cluster.namespace_list() }.inputs().await,
    };
    look(pool.inner(), &conn, &inputs, errors, &crate::backup::commands::copies_folder(&app)).await
}

/// Without a reason it counts again.
#[tauri::command]
pub async fn put_outage_aside(pool: State<'_, DbPool>, cluster_id: String, key: String, reason: Option<String>) -> CmdResult<()> {
    aside::set(pool.inner(), &cluster_id, &key, reason.as_deref()).await
}
