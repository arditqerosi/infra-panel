//! What the screens call.

use super::run::{SharedPipelineRegistry, Start, begin, image_checks, lock_spec, registry_account, registry_credentials, repo};
use crate::audit;
use crate::cluster::repository as cluster_repository;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::lease::{self, LockInfo};
use crate::pipeline::executor::Executor;
use crate::pipeline::model::{PipelineRun, RunDetail, RunPage};
use crate::pipeline::registry::ImageCheck;
use crate::pipeline::versions::{self, valid_version, Version};
use crate::pipeline::repository;
use crate::profile;
use crate::secrets;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn list_versions(pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<Vec<Version>> {
    let cluster = cluster_repository::find(pool.inner(), &cluster_id).await?;
    let loaded = profile::load(pool.inner(), &cluster, None).await?;
    let spec = loaded
        .profile
        .versions
        .ok_or("The profile has no `versions` section")?;
    let executor = Executor::for_cluster(pool.inner(), &cluster).await?;
    versions::list(&executor, repo(&cluster)?, &spec).await
}

/// Whether the images of a version are in the registry. An empty list = the profile names none.
#[tauri::command]
pub async fn check_version_images(
    pool: State<'_, DbPool>,
    cluster_id: String,
    version: String,
) -> CmdResult<Vec<ImageCheck>> {
    valid_version(&version)?;
    let cluster = cluster_repository::find(pool.inner(), &cluster_id).await?;
    let loaded = profile::load(pool.inner(), &cluster, None).await?;
    Ok(image_checks(&cluster_id, &loaded.profile, &version).await)
}

#[tauri::command]
pub async fn set_registry_credentials(cluster_id: String, username: String, token: String) -> CmdResult<()> {
    if token.trim().is_empty() {
        return secrets::delete(&registry_account(&cluster_id));
    }
    secrets::set(
        &registry_account(&cluster_id),
        format!("{}\n{}", username.trim(), token.trim()).as_bytes(),
    )
}

#[tauri::command]
pub async fn has_registry_credentials(cluster_id: String) -> CmdResult<bool> {
    Ok(registry_credentials(&cluster_id).is_some())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_pipeline(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    registry: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    version: String,
    kind: String,
    only_step: Option<String>,
    continue_run: Option<String>,
    skip_image_check: Option<bool>,
    run_id: Option<String>,
) -> CmdResult<PipelineRun> {
    let start = Start { version, kind, only_step, continue_run, skip_image_check: skip_image_check.unwrap_or(false), run_id };
    begin(&app, pool.inner(), clusters.inner(), registry.inner(), &cluster_id, start).await
}

/// Asks a run to stop. It ends after the step that is running: a step is never cut in half.
#[tauri::command]
pub async fn stop_pipeline(registry: State<'_, SharedPipelineRegistry>, run_id: String) -> CmdResult<()> {
    let running = registry.running.lock().await;
    match running.values().find(|(id, _)| *id == run_id) {
        Some((_, stop)) => {
            stop.store(true, Ordering::Relaxed);
            Ok(())
        }
        None => Err("That run is not in progress".to_string()),
    }
}

#[tauri::command]
pub async fn list_pipeline_runs(
    pool: State<'_, DbPool>,
    cluster_id: String,
    limit: i64,
    offset: i64,
    search: Option<String>,
) -> CmdResult<RunPage> {
    repository::list(pool.inner(), &cluster_id, limit, offset, &search.unwrap_or_default()).await
}

#[tauri::command]
pub async fn get_pipeline_run(pool: State<'_, DbPool>, run_id: String) -> CmdResult<RunDetail> {
    repository::detail(pool.inner(), &run_id).await
}

#[tauri::command]
pub async fn deploy_lock_status(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Option<LockInfo>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let Some(spec) = lock_spec(pool.inner(), &conn.cluster).await? else {
        return Ok(None);
    };
    lease::status(&conn.client, &spec.namespace, &spec.name).await
}

#[tauri::command]
pub async fn force_release_deploy_lock(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<()> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let spec = lock_spec(pool.inner(), &conn.cluster)
        .await?
        .ok_or("The profile has no deploy lock")?;
    let result = lease::force_release(&conn.client, &spec.namespace, &spec.name).await;
    audit::record(
        pool.inner(),
        "cluster",
        &cluster_id,
        "force-release-lock",
        &format!("{}/{}", spec.namespace, spec.name),
        None,
        &result,
    )
    .await;
    result
}
