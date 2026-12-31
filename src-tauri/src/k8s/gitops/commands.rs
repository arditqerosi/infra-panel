use super::guard::{self, Guard, ManagedPackage};
use super::list::{self, Overview, Types};
use super::owner::{Kind, Tool};
use super::act;
use crate::audit;
use crate::cluster::service::{ensure_confirmed, ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::helm;
use crate::k8s::rights::shown;
use crate::pipeline::run::{ensure_no_deploy, SharedPipelineRegistry};
use tauri::State;

/// Which of the tools the cluster has. Empty = none.
#[tauri::command]
pub async fn gitops_tools(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Vec<Tool>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    Ok(Types::of(&conn.client).await?.tools())
}

#[tauri::command]
pub async fn list_gitops(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Overview> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    list::overview(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

/// What a tool would do with a change to this object. `kind`: such as `Deployment`.
#[tauri::command]
pub async fn guard_object(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, kind: String, namespace: String, name: String) -> CmdResult<Guard> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let namespaces = conn.cluster.namespace_list();
    let own = match kind.as_str() {
        "Application" => Some(Kind::Application),
        "Kustomization" => Some(Kind::Kustomization),
        "HelmRelease" => Some(Kind::HelmRelease),
        _ => None,
    };
    if let Some(own) = own {
        // Its own object is often in the namespace of the tool. What counts is where it writes to.
        act::find(&conn.client, namespaces.as_deref(), own, &namespace, &name).await?;
    } else if !shown(namespaces.as_deref(), Some(&namespace)) {
        return Err(format!("The namespace {namespace} is not one of those shown here"));
    }
    guard::object(&conn.client, &kind, &namespace, &name).await
}

#[tauri::command]
pub async fn guard_package(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, name: String) -> CmdResult<Guard> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    if !shown(conn.cluster.namespace_list().as_deref(), Some(&namespace)) {
        return Err(format!("The namespace {namespace} is not one of those shown here"));
    }
    guard::package(&conn.client, &namespace, &name).await
}

#[tauri::command]
pub async fn managed_packages(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Vec<ManagedPackage>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let releases = helm::list(&conn.client, conn.cluster.namespace_list().as_deref()).await?;
    let names: Vec<_> = releases.into_iter().map(|release| (release.namespace, release.name)).collect();
    guard::packages(&conn.client, &names).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sync_gitops(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    kind: Kind,
    namespace: String,
    name: String,
    confirmed: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    ensure_confirmed(&conn.cluster, &name, &confirmed)?;
    ensure_no_deploy(pool.inner(), &conn, runs.inner()).await?;
    let result = act::sync(&conn.client_once, conn.cluster.namespace_list().as_deref(), kind, &namespace, &name).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "gitops sync", &format!("{} {namespace}/{name}", kind.name()), None, &result).await;
    result
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn pause_gitops(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    kind: Kind,
    namespace: String,
    name: String,
    paused: bool,
    confirmed: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    ensure_confirmed(&conn.cluster, &name, &confirmed)?;
    let result = act::pause(&conn.client_once, conn.cluster.namespace_list().as_deref(), (kind, &namespace, &name), paused).await;
    let action = if paused { "gitops pause" } else { "gitops resume" };
    audit::record(pool.inner(), "cluster", &cluster_id, action, &format!("{} {namespace}/{name}", kind.name()), None, &result).await;
    result
}
