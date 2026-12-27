use crate::audit;
use crate::db::DbPool;
use crate::deployment::model::Deployment;
use crate::deployment::service::{self, DeployKind};
use crate::error::{map_err, CmdResult};
use crate::project::repository as project;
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

/// `anyway`: the person was told what CI says and deploys all the same.
#[tauri::command]
pub async fn trigger_deploy(
    app: AppHandle,
    pool: State<'_, DbPool>,
    project_id: String,
    anyway: bool,
) -> CmdResult<Deployment> {
    if !anyway {
        return service::start(app, pool.inner().clone(), &project_id, DeployKind::Manual).await;
    }
    let project = project::find(pool.inner(), &project_id).await?;
    let result = service::start(app, pool.inner().clone(), &project_id, DeployKind::Anyway).await;
    audit::record(pool.inner(), "server", &project.server_id, "deploy-without-ci", &project.name, None, &result).await;
    result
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
