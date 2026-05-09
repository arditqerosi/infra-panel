use crate::db::DbPool;
use crate::deployment::model::{Deployment, DeploymentStatus};
use crate::deployment::service;
use crate::error::{map_err, CmdResult};
use crate::project::model::Project;
use crate::server::model::Server;
use chrono::Utc;
use tauri::{AppHandle, State};
use uuid::Uuid;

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
    let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(&project_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Project not found".to_string())?;
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&project.server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;

    let deployment_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();

    sqlx::query("INSERT INTO deployments (id, project_id, status, started_at) VALUES (?, ?, ?, ?)")
        .bind(&deployment_id)
        .bind(&project_id)
        .bind(DeploymentStatus::Running.as_str())
        .bind(&now)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;

    let deployment = Deployment {
        id: deployment_id.clone(),
        project_id: project_id.clone(),
        status: DeploymentStatus::Running.as_str().to_string(),
        commit_hash: None,
        log: None,
        started_at: now,
        finished_at: None,
    };

    let pool_bg = pool.inner().clone();
    let app_bg = app.clone();
    tauri::async_runtime::spawn(async move {
        service::run_deploy_task(app_bg, pool_bg, deployment_id, project, server).await;
    });

    Ok(deployment)
}
