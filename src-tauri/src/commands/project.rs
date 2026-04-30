use crate::db::DbPool;
use crate::models::{CreateProject, DiscoveredProject, Project, Server, UpdateProject};
use crate::ssh::SshConnection;
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

use super::{map_err, CmdResult};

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
        r#"
        INSERT INTO projects (id, server_id, name, repo_url, branch, deploy_path, compose_file, pre_deploy, post_deploy, auto_deploy, discovered, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?)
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
    .bind(is_discovered)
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

    sqlx::query(
        "UPDATE projects SET name = ?, repo_url = ?, branch = ?, deploy_path = ?, compose_file = ?, pre_deploy = ?, post_deploy = ? WHERE id = ?",
    )
    .bind(&data.name)
    .bind(&data.repo_url)
    .bind(&branch)
    .bind(&data.deploy_path)
    .bind(&compose_file)
    .bind(&data.pre_deploy)
    .bind(&data.post_deploy)
    .bind(&data.id)
    .execute(pool.inner())
    .await
    .map_err(map_err)?;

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
        auto_deploy: existing.auto_deploy,
        discovered: existing.discovered,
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
    Ok(())
}

#[tauri::command]
pub async fn list_server_projects(
    pool: State<'_, DbPool>,
    server_id: String,
) -> CmdResult<Vec<Project>> {
    sqlx::query_as::<_, Project>(
        "SELECT * FROM projects WHERE server_id = ? ORDER BY name",
    )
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

    let conn = match server.auth_type.as_str() {
        "password" => {
            let password = server.password_encrypted.ok_or("Password not found")?;
            let password = String::from_utf8(password).map_err(map_err)?;
            SshConnection::connect_with_password(
                &server.host,
                server.port as u16,
                &server.username,
                &password,
            )
            .await
            .map_err(map_err)?
        }
        _ => {
            let ssh_key = server.ssh_key_encrypted.ok_or("SSH key not found")?;
            let ssh_key = String::from_utf8(ssh_key).map_err(map_err)?;
            SshConnection::connect_with_key(
                &server.host,
                server.port as u16,
                &server.username,
                &ssh_key,
            )
            .await
            .map_err(map_err)?
        }
    };

    let find_cmd = r#"find /home /opt /srv /var /root -maxdepth 5 \( -name "docker-compose.yml" -o -name "docker-compose.yaml" -o -name "compose.yml" -o -name "compose.yaml" \) -type f 2>/dev/null || true"#;
    let output = conn.execute(find_cmd).await.map_err(map_err)?;

    let mut discovered: Vec<DiscoveredProject> = Vec::new();

    for line in output.lines() {
        let path = line.trim();
        if path.is_empty() {
            continue;
        }

        let compose_file = std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let deploy_path = std::path::Path::new(path)
            .parent()
            .unwrap_or(std::path::Path::new("/"))
            .to_string_lossy()
            .to_string();

        let name = std::path::Path::new(&deploy_path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let cat_cmd = format!("grep -E '^  [a-zA-Z]' {} 2>/dev/null | sed 's/:.*//' | tr -d ' ' || true", path);
        let services_output = conn.execute(&cat_cmd).await.unwrap_or_default();
        let services: Vec<String> = services_output
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        discovered.push(DiscoveredProject {
            name: if name.is_empty() { "unknown".to_string() } else { name },
            deploy_path,
            compose_file,
            services,
        });
    }

    Ok(discovered)
}
