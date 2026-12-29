use super::addresses::{self, AddressProblem};
use super::key::{self, KeyState};
use super::limits::{self, Amounts, Capacity, NamespaceUse};
use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::cluster::repository;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::files::ask_save_path;
use crate::k8s::rights::list as list_all;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, State};

const KEY_DAYS: [i64; 3] = [30, 90, 365];

#[derive(Debug, Serialize)]
pub struct Sharing {
    /// Of the project, or of every project of the cluster.
    pub namespaces: Vec<NamespaceUse>,
    /// `None` when no server takes pods.
    pub capacity: Option<Capacity>,
    /// Between the projects of the cluster. A project gets those about itself.
    pub addresses: Vec<AddressProblem>,
    /// What could not be read; the rest is still shown.
    pub errors: Vec<String>,
}

pub async fn look(pool: &DbPool, conn: &ClusterConn) -> Result<Sharing, String> {
    let cluster = &conn.cluster;
    let wanted: Vec<String> = match cluster.part_of {
        Some(_) => cluster.namespace_list().unwrap_or_default(),
        None => repository::projects_of(pool, &cluster.id).await?.iter().filter_map(Cluster::namespace_list).flatten().collect(),
    };
    let (found, ingresses) = tokio::join!(limits::read(&conn.client), list_all(&conn.client, "list web addresses"));
    let mut errors = Vec::new();
    let found = found.map_err(|e| errors.push(e)).ok();
    let ingresses = ingresses.map_err(|e| errors.push(e)).unwrap_or_default();
    Ok(Sharing {
        namespaces: found.iter().flat_map(|found| wanted.iter().map(|n| limits::of(found, n))).collect(),
        capacity: found.as_ref().and_then(limits::capacity),
        addresses: addresses::problems(&ingresses)
            .into_iter()
            .filter(|p| cluster.part_of.is_none() || p.namespaces.iter().any(|n| wanted.contains(n)))
            .collect(),
        errors,
    })
}

#[tauri::command]
pub async fn cluster_sharing(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Sharing> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    look(pool.inner(), &conn).await
}

/// A project that may be changed.
async fn project(pool: &DbPool, clusters: &SharedClusterManager, id: &str) -> Result<Arc<ClusterConn>, String> {
    let conn = clusters.get(pool, id).await?;
    ensure_writable(&conn.cluster)?;
    if conn.cluster.part_of.is_none() {
        return Err(format!("{} is not a project of a cluster", conn.cluster.name));
    }
    Ok(conn)
}

fn ensure_own(cluster: &Cluster, namespace: &str) -> Result<(), String> {
    match cluster.namespace_list().is_some_and(|own| own.iter().any(|n| n == namespace)) {
        true => Ok(()),
        false => Err(format!("The namespace {namespace} does not belong to {}", cluster.name)),
    }
}

/// `amounts`: `None` removes the limits that this app set.
#[tauri::command]
pub async fn set_project_limits(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    namespace: String,
    amounts: Option<Amounts>,
) -> CmdResult<()> {
    let conn = project(pool.inner(), &clusters, &cluster_id).await?;
    ensure_own(&conn.cluster, &namespace)?;
    let (action, result) = match &amounts {
        Some(amounts) => ("set limits", limits::set(&conn.client, &namespace, amounts).await),
        None => ("remove limits", limits::remove(&conn.client, &namespace).await),
    };
    audit::record(pool.inner(), "cluster", &cluster_id, action, &namespace, amounts.map(|a| a.to_string()), &result).await;
    result
}

#[tauri::command]
pub async fn project_key(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<KeyState> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    key::state(&conn.client, &conn.cluster).await
}

/// Writes a new key to a file that the person chooses. Returns when it ends, `None` when the
/// dialog was closed.
#[tauri::command]
pub async fn create_project_key(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    days: i64,
) -> CmdResult<Option<String>> {
    if !KEY_DAYS.contains(&days) {
        return Err(format!("A key cannot last {days} days"));
    }
    let conn = project(pool.inner(), &clusters, &cluster_id).await?;
    let first = conn.cluster.namespace_list().unwrap_or_default().into_iter().next().unwrap_or_default();
    let Some(path) = ask_save_path(&app, &format!("{first}-deploy.kubeconfig")).await? else {
        return Ok(None);
    };
    let result = async {
        let made = key::create(&conn.client, &conn.cluster, days).await?;
        // First: a key that is in a file must be shown, so that it can be ended.
        key::remember(&conn.client, &conn.cluster, &made.until).await?;
        key::write_private(&path, &key::kubeconfig(&conn.api, &conn.cluster, &made.token)?)?;
        Ok(made.until)
    }
    .await;
    audit::record(pool.inner(), "cluster", &cluster_id, "create deploy key", &conn.cluster.name, result.as_ref().ok().map(|until| format!("until {until}")), &result).await;
    result.map(Some)
}

#[tauri::command]
pub async fn end_project_keys(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<()> {
    let conn = project(pool.inner(), &clusters, &cluster_id).await?;
    let result = key::end_all(&conn.client, &conn.cluster).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "end deploy keys", &conn.cluster.name, None, &result).await;
    result
}
