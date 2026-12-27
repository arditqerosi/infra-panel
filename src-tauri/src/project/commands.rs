use crate::backup::schedule;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::project::model::{CreateProject, DiscoveredProject, Project, UpdateProject, BY_APP, BY_CI};
use crate::server::model::Server;
use crate::server::service::ssh_connect;
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

#[tauri::command]
pub async fn list_projects(pool: State<'_, DbPool>) -> CmdResult<Vec<Project>> {
    sqlx::query_as::<_, Project>("SELECT * FROM projects ORDER BY name")
        .fetch_all(pool.inner())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn get_project(pool: State<'_, DbPool>, id: String) -> CmdResult<Option<Project>> {
    sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(&id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn create_project(
    pool: State<'_, DbPool>,
    data: CreateProject,
    #[allow(unused)] discovered: Option<bool>,
) -> CmdResult<Project> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let branch = data.branch.unwrap_or_else(|| "main".to_string());
    let compose_file = data
        .compose_file
        .unwrap_or_else(|| "docker-compose.yml".to_string());
    let is_discovered = discovered.unwrap_or(false);

    sqlx::query(
        r#"INSERT INTO projects (id, server_id, name, repo_url, branch, deploy_path, compose_file, pre_deploy, post_deploy, auto_deploy, discovered, environment, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)"#,
    )
    .bind(&id)
    .bind(&data.server_id)
    .bind(&data.name)
    .bind(&data.repo_url)
    .bind(&branch)
    .bind(&data.deploy_path)
    .bind(&compose_file)
    .bind(&data.pre_deploy)
    .bind(&data.post_deploy)
    .bind(is_discovered)
    .bind(&data.environment)
    .bind(&now)
    .execute(pool.inner())
    .await
    .map_err(map_err)?;

    Ok(Project {
        id,
        server_id: data.server_id,
        name: data.name,
        repo_url: data.repo_url,
        branch,
        deploy_path: data.deploy_path,
        compose_file,
        pre_deploy: data.pre_deploy,
        post_deploy: data.post_deploy,
        auto_deploy: false,
        discovered: is_discovered,
        environment: data.environment,
        backup_before_deploy: false,
        backup_schedule: None,
        backup_hour: 3,
        backup_copy_to: None,
        deployed_by: BY_APP.to_string(),
        only_when_ci_passed: false,
        created_at: now,
    })
}

#[tauri::command]
pub async fn update_project(pool: State<'_, DbPool>, data: UpdateProject) -> CmdResult<Project> {
    let existing = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(&data.id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Project not found".to_string())?;
    let branch = data.branch.unwrap_or(existing.branch);
    let compose_file = data.compose_file.unwrap_or(existing.compose_file);
    schedule::check(data.backup_schedule.as_deref(), data.backup_hour)?;
    if data.backup_copy_to.as_deref() == Some(existing.server_id.as_str()) {
        return Err("Copies on the project's own server would be lost with it. Choose another place.".to_string());
    }
    if ![BY_APP, BY_CI].contains(&data.deployed_by.as_str()) {
        return Err("A project is deployed by this app or by CI".to_string());
    }
    if data.deployed_by == BY_CI && data.repo_url.is_none() {
        return Err("Only a project with a git repository can be deployed by CI".to_string());
    }

    sqlx::query("UPDATE projects SET name = ?, repo_url = ?, branch = ?, deploy_path = ?, compose_file = ?, pre_deploy = ?, post_deploy = ?, environment = ?, auto_deploy = ?, backup_before_deploy = ?, backup_schedule = ?, backup_hour = ?, backup_copy_to = ?, deployed_by = ?, only_when_ci_passed = ? WHERE id = ?")
        .bind(&data.name)
        .bind(&data.repo_url)
        .bind(&branch)
        .bind(&data.deploy_path)
        .bind(&compose_file)
        .bind(&data.pre_deploy)
        .bind(&data.post_deploy)
        .bind(&data.environment)
        .bind(data.auto_deploy)
        .bind(data.backup_before_deploy)
        .bind(&data.backup_schedule)
        .bind(data.backup_hour)
        .bind(&data.backup_copy_to)
        .bind(&data.deployed_by)
        .bind(data.only_when_ci_passed)
        .bind(&data.id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    if (&data.backup_schedule, data.backup_hour) != (&existing.backup_schedule, existing.backup_hour) {
        schedule::start_from_now(pool.inner(), &data.id).await?;
    }

    Ok(Project {
        id: data.id,
        server_id: existing.server_id,
        name: data.name,
        repo_url: data.repo_url,
        branch,
        deploy_path: data.deploy_path,
        compose_file,
        pre_deploy: data.pre_deploy,
        post_deploy: data.post_deploy,
        auto_deploy: data.auto_deploy,
        discovered: existing.discovered,
        environment: data.environment,
        backup_before_deploy: data.backup_before_deploy,
        backup_schedule: data.backup_schedule,
        backup_hour: data.backup_hour,
        backup_copy_to: data.backup_copy_to,
        deployed_by: data.deployed_by,
        only_when_ci_passed: data.only_when_ci_passed,
        created_at: existing.created_at,
    })
}

#[tauri::command]
pub async fn delete_project(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM projects WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    crate::project::env::forget(&id);
    Ok(())
}

#[tauri::command]
pub async fn list_server_projects(
    pool: State<'_, DbPool>,
    server_id: String,
) -> CmdResult<Vec<Project>> {
    sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE server_id = ? ORDER BY name")
        .bind(&server_id)
        .fetch_all(pool.inner())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn discover_projects(
    pool: State<'_, DbPool>,
    server_id: String,
) -> CmdResult<Vec<DiscoveredProject>> {
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;
    let conn = ssh_connect(&server).await?;
    crate::runtime::compose::discover(&conn).await
}
