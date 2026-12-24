use crate::db::DbPool;
use crate::deployment::model::Deployment;
use crate::deployment::service::{self, DeployKind};
use crate::error::{map_err, CmdResult};
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn list_deployments(
    pool: State<'_, DbPool>,
    project_id: String,
) -> CmdResult<Vec<Deployment>> {
    sqlx::query_as::<_, Deployment>(
        "SELECT * FROM deployments WHERE project_id = ? ORDER BY started_at DESC LIMIT 50",
    )
    .bind(&project_id)
    .fetch_all(pool.inner())
    .await
    .map_err(map_err)
}

#[tauri::command]
pub async fn trigger_deploy(
    app: AppHandle,
    pool: State<'_, DbPool>,
    project_id: String,
) -> CmdResult<Deployment> {
    service::start(app, pool.inner().clone(), &project_id, DeployKind::Manual).await
}

/// Deploys the code of an earlier commit again. Data and volumes stay as they are.
#[tauri::command]
pub async fn rollback_deploy(
    app: AppHandle,
    pool: State<'_, DbPool>,
    project_id: String,
    commit: String,
) -> CmdResult<Deployment> {
    service::start(app, pool.inner().clone(), &project_id, DeployKind::Rollback(commit)).await
}
