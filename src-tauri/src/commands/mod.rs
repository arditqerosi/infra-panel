use crate::db::DbPool;
use crate::models::{CreateProject, CreateServer, Deployment, Project, Server};
use crate::ssh::SshConnection;
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

type CmdResult<T> = Result<T, String>;

fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ============ Servers ============

#[tauri::command]
pub async fn list_servers(pool: State<'_, DbPool>) -> CmdResult<Vec<Server>> {
    sqlx::query_as::<_, Server>("SELECT * FROM servers ORDER BY name")
        .fetch_all(pool.inner())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn get_server(pool: State<'_, DbPool>, id: String) -> CmdResult<Option<Server>> {
    sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn create_server(pool: State<'_, DbPool>, data: CreateServer) -> CmdResult<Server> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let port = data.port.unwrap_or(22);

    // TODO: Encrypt the SSH key before storing
    let ssh_key_encrypted = data.ssh_private_key.as_bytes().to_vec();

    sqlx::query(
        r#"
        INSERT INTO servers (id, name, host, port, username, ssh_key_encrypted, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(&id)
    .bind(&data.name)
    .bind(&data.host)
    .bind(port)
    .bind(&data.username)
    .bind(&ssh_key_encrypted)
    .bind(&now)
    .execute(pool.inner())
    .await
    .map_err(map_err)?;

    Ok(Server {
        id,
        name: data.name,
        host: data.host,
        port,
        username: data.username,
        ssh_key_encrypted,
        created_at: now,
    })
}

#[tauri::command]
pub async fn delete_server(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM servers WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn test_server_connection(pool: State<'_, DbPool>, id: String) -> CmdResult<String> {
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;

    // TODO: Decrypt the SSH key
    let ssh_key = String::from_utf8(server.ssh_key_encrypted).map_err(map_err)?;

    let conn = SshConnection::connect(&server.host, server.port as u16, &server.username, &ssh_key)
        .await
        .map_err(map_err)?;

    let result = conn.test_connection().await.map_err(map_err)?;

    Ok(result)
}

// ============ Projects ============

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
pub async fn create_project(pool: State<'_, DbPool>, data: CreateProject) -> CmdResult<Project> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let branch = data.branch.unwrap_or_else(|| "main".to_string());
    let compose_file = data
        .compose_file
        .unwrap_or_else(|| "docker-compose.yml".to_string());

    sqlx::query(
        r#"
        INSERT INTO projects (id, server_id, name, repo_url, branch, deploy_path, compose_file, pre_deploy, post_deploy, auto_deploy, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?)
        "#,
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
        created_at: now,
    })
}

#[tauri::command]
pub async fn delete_project(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM projects WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    Ok(())
}

// ============ Deployments ============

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
pub async fn trigger_deploy(pool: State<'_, DbPool>, project_id: String) -> CmdResult<Deployment> {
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

    // Create deployment record
    sqlx::query(
        "INSERT INTO deployments (id, project_id, status, started_at) VALUES (?, ?, 'running', ?)",
    )
    .bind(&deployment_id)
    .bind(&project_id)
    .bind(&now)
    .execute(pool.inner())
    .await
    .map_err(map_err)?;

    // TODO: Decrypt SSH key
    let ssh_key = String::from_utf8(server.ssh_key_encrypted).map_err(map_err)?;

    let conn = SshConnection::connect(&server.host, server.port as u16, &server.username, &ssh_key)
        .await
        .map_err(map_err)?;

    // Build deploy script
    let deploy_script = build_deploy_script(&project);

    let result = conn.execute(&deploy_script).await;

    let finished_at = Utc::now().to_rfc3339();
    let (status, log) = match result {
        Ok(output) => ("success", output),
        Err(e) => ("failed", e.to_string()),
    };

    sqlx::query("UPDATE deployments SET status = ?, log = ?, finished_at = ? WHERE id = ?")
        .bind(status)
        .bind(&log)
        .bind(&finished_at)
        .bind(&deployment_id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;

    Ok(Deployment {
        id: deployment_id,
        project_id,
        status: status.to_string(),
        commit_hash: None,
        log: Some(log),
        started_at: now,
        finished_at: Some(finished_at),
    })
}

fn build_deploy_script(project: &Project) -> String {
    let mut script = String::new();

    script.push_str(&format!("cd {} && ", project.deploy_path));

    if let Some(ref pre) = project.pre_deploy {
        script.push_str(&format!("{} && ", pre));
    }

    script.push_str(&format!(
        r#"git fetch origin && \
git reset --hard origin/{} && \
docker-compose -f {} pull && \
docker-compose -f {} down && \
docker-compose -f {} up -d --build"#,
        project.branch, project.compose_file, project.compose_file, project.compose_file
    ));

    if let Some(ref post) = project.post_deploy {
        script.push_str(&format!(" && {}", post));
    }

    script
}
