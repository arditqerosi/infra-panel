//! What the screens call.

use super::free::{free, is_freed, out_of_service};
use super::plan::{node_of, plan, GonePlan};
use crate::audit;
use crate::backup::commands::copies_folder;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::cluster::setup::start_gone_removal;
use crate::db::DbPool;
use crate::error::CmdResult;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn plan_gone_server(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String) -> CmdResult<GonePlan> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    plan(pool.inner(), &conn, &copies_folder(&app), &node).await
}

fn confirmed(typed: &str, node: &str) -> Result<(), String> {
    if typed.trim() == node { Ok(()) } else { Err("Type the name of the server to confirm that it is off".to_string()) }
}

/// `typed`: the name of the node, by which the person says that it is off. `start_empty`: the
/// apps whose data was only there get an empty volume. Returns the claims of those.
#[tauri::command]
pub async fn free_gone_server(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    node: String,
    typed: String,
    start_empty: bool,
) -> CmdResult<Vec<String>> {
    let pool = pool.inner();
    let conn = clusters.get(pool, &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    confirmed(&typed, &node)?;
    // It may have come back since the screen was opened.
    if let Some(why) = plan(pool, &conn, &copies_folder(&app), &node).await?.refused {
        return Err(why);
    }
    let result = free(pool, &conn, &node, start_empty).await;
    let detail = start_empty.then(|| "its apps start with an empty volume".to_string());
    audit::record(pool, "cluster", &cluster_id, "free-gone-server", &node, detail, &result).await;
    result
}

/// The server is back and takes apps again.
#[tauri::command]
pub async fn take_back_gone_server(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String) -> CmdResult<()> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let result = out_of_service(&conn.client, &node, false).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "take-back-gone-server", &node, None, &result).await;
    result
}

/// Takes it out of a cluster that this app made, without asking the server. Returns the id of the
/// change; it is followed like the making of a cluster.
#[tauri::command]
pub async fn remove_gone_server(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String, typed: String) -> CmdResult<String> {
    let pool = pool.inner();
    let conn = clusters.get(pool, &cluster_id).await?;
    confirmed(&typed, &node)?;
    if !is_freed(&node_of(&conn, &node).await?) {
        return Err("Free its apps first: that also keeps its volumes.".to_string());
    }
    if let Some(why) = plan(pool, &conn, &copies_folder(&app), &node).await?.refused {
        return Err(why);
    }
    start_gone_removal(app, pool, &conn, &node).await
}
