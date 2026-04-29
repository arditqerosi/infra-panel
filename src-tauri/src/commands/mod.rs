use crate::db::DbPool;
use crate::models::{AuthType, CreateProject, CreateServer, Deployment, Project, Server, UpdateServer};
use crate::session::{PtySessionManager, SessionManager};
use crate::ssh::{SshConnection, SshSession};
use chrono::Utc;
use tauri::{AppHandle, Emitter, State};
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

    let auth_type_str = match data.auth_type {
        AuthType::Key => "key",
        AuthType::Password => "password",
    };

    // TODO: Encrypt credentials before storing
    let ssh_key_encrypted = data.ssh_private_key.map(|k| k.as_bytes().to_vec());
    let password_encrypted = data.password.map(|p| p.as_bytes().to_vec());

    // Validate auth data
    match data.auth_type {
        AuthType::Key if ssh_key_encrypted.is_none() => {
            return Err("SSH private key is required for key authentication".to_string());
        }
        AuthType::Password if password_encrypted.is_none() => {
            return Err("Password is required for password authentication".to_string());
        }
        _ => {}
    }

    sqlx::query(
        r#"
        INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, password_encrypted, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(&id)
    .bind(&data.name)
    .bind(&data.host)
    .bind(port)
    .bind(&data.username)
    .bind(auth_type_str)
    .bind(&ssh_key_encrypted)
    .bind(&password_encrypted)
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
        auth_type: auth_type_str.to_string(),
        ssh_key_encrypted,
        password_encrypted,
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
pub async fn update_server(pool: State<'_, DbPool>, data: UpdateServer) -> CmdResult<Server> {
    let existing = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&data.id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;

    let auth_type_str = match data.auth_type {
        AuthType::Key => "key",
        AuthType::Password => "password",
    };

    let ssh_key_encrypted = if let Some(ref key) = data.ssh_private_key {
        if !key.is_empty() {
            Some(key.as_bytes().to_vec())
        } else {
            existing.ssh_key_encrypted
        }
    } else {
        existing.ssh_key_encrypted
    };

    let password_encrypted = if let Some(ref pwd) = data.password {
        if !pwd.is_empty() {
            Some(pwd.as_bytes().to_vec())
        } else {
            existing.password_encrypted
        }
    } else {
        existing.password_encrypted
    };

    match data.auth_type {
        AuthType::Key if ssh_key_encrypted.is_none() => {
            return Err("SSH private key is required for key authentication".to_string());
        }
        AuthType::Password if password_encrypted.is_none() => {
            return Err("Password is required for password authentication".to_string());
        }
        _ => {}
    }

    sqlx::query(
        "UPDATE servers SET name = ?, host = ?, port = ?, username = ?, auth_type = ?, ssh_key_encrypted = ?, password_encrypted = ? WHERE id = ?",
    )
    .bind(&data.name)
    .bind(&data.host)
    .bind(data.port)
    .bind(&data.username)
    .bind(auth_type_str)
    .bind(&ssh_key_encrypted)
    .bind(&password_encrypted)
    .bind(&data.id)
    .execute(pool.inner())
    .await
    .map_err(map_err)?;

    Ok(Server {
        id: data.id,
        name: data.name,
        host: data.host,
        port: data.port,
        username: data.username,
        auth_type: auth_type_str.to_string(),
        ssh_key_encrypted,
        password_encrypted,
        created_at: existing.created_at,
    })
}

#[tauri::command]
pub async fn test_server_connection(pool: State<'_, DbPool>, id: String) -> CmdResult<String> {
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;

    let conn = match server.auth_type.as_str() {
        "password" => {
            let password = server
                .password_encrypted
                .ok_or("Password not found")?;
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
            let ssh_key = server
                .ssh_key_encrypted
                .ok_or("SSH key not found")?;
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

    let result = conn.test_connection().await.map_err(map_err)?;

    Ok(result)
}

#[tauri::command]
pub async fn connect_server(
    pool: State<'_, DbPool>,
    sessions: State<'_, SessionManager>,
    server_id: String,
) -> CmdResult<String> {
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;

    let mut session = match server.auth_type.as_str() {
        "password" => {
            let password = server
                .password_encrypted
                .ok_or("Password not found")?;
            let password = String::from_utf8(password).map_err(map_err)?;
            SshSession::connect_with_password(
                &server.host,
                server.port as u16,
                &server.username,
                &password,
            )
            .await
            .map_err(map_err)?
        }
        _ => {
            let ssh_key = server
                .ssh_key_encrypted
                .ok_or("SSH key not found")?;
            let ssh_key = String::from_utf8(ssh_key).map_err(map_err)?;
            SshSession::connect_with_key(
                &server.host,
                server.port as u16,
                &server.username,
                &ssh_key,
            )
            .await
            .map_err(map_err)?
        }
    };

    // Start interactive shell
    session.start_shell().await.map_err(map_err)?;

    let mut sessions = sessions.lock().await;
    sessions.insert(server_id.clone(), session);

    Ok(format!("Connected to {}", server.name))
}

#[tauri::command]
pub async fn disconnect_server(
    sessions: State<'_, SessionManager>,
    server_id: String,
) -> CmdResult<String> {
    let mut sessions = sessions.lock().await;
    if sessions.remove(&server_id).is_some() {
        Ok("Disconnected".to_string())
    } else {
        Ok("No active session".to_string())
    }
}

#[tauri::command]
pub async fn execute_command(
    pool: State<'_, DbPool>,
    sessions: State<'_, SessionManager>,
    server_id: String,
    command: String,
) -> CmdResult<String> {
    let mut sessions = sessions.lock().await;

    if let Some(session) = sessions.get_mut(&server_id) {
        let output = session.send_command(&command).await.map_err(map_err)?;
        return Ok(output);
    }

    drop(sessions);

    // Fallback: create temporary connection if not connected
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found. Use 'connect' first.".to_string())?;

    let conn = match server.auth_type.as_str() {
        "password" => {
            let password = server
                .password_encrypted
                .ok_or("Password not found")?;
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
            let ssh_key = server
                .ssh_key_encrypted
                .ok_or("SSH key not found")?;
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

    let cmd = format!("export TERM=xterm && {}", command);
    let output = conn.execute(&cmd).await.map_err(map_err)?;
    Ok(output)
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

    let conn = match server.auth_type.as_str() {
        "password" => {
            let password = server
                .password_encrypted
                .ok_or("Password not found")?;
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
            let ssh_key = server
                .ssh_key_encrypted
                .ok_or("SSH key not found")?;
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

// ============ PTY Terminal ============

#[tauri::command]
pub async fn start_pty(
    app: AppHandle,
    pool: State<'_, DbPool>,
    pty_sessions: State<'_, PtySessionManager>,
    server_id: String,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
    // Close existing session first to stop any running reader task
    {
        let mut sessions = pty_sessions.lock().await;
        sessions.remove(&server_id);
    }

    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or("Server not found")?;

    let session = match server.auth_type.as_str() {
        "password" => {
            let password = server.password_encrypted.ok_or("Password not found")?;
            let password = String::from_utf8(password).map_err(map_err)?;
            SshSession::connect_with_password(&server.host, server.port as u16, &server.username, &password)
                .await
                .map_err(map_err)?
        }
        _ => {
            let ssh_key = server.ssh_key_encrypted.ok_or("SSH key not found")?;
            let ssh_key = String::from_utf8(ssh_key).map_err(map_err)?;
            SshSession::connect_with_key(&server.host, server.port as u16, &server.username, &ssh_key)
                .await
                .map_err(map_err)?
        }
    };

    let pty = session.start_pty_shell(cols, rows).await.map_err(map_err)?;
    
    {
        let mut sessions = pty_sessions.lock().await;
        sessions.insert(server_id.clone(), pty);
    }

    // Spawn output reader task
    let pty_sessions_clone = pty_sessions.inner().clone();
    let server_id_clone = server_id.clone();
    
    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            let data = {
                let mut sessions = pty_sessions_clone.lock().await;
                if let Some(pty) = sessions.get_mut(&server_id_clone) {
                    match tokio::time::timeout(
                        tokio::time::Duration::from_millis(100),
                        pty.read(&mut buf),
                    )
                    .await
                    {
                        Ok(Ok(0)) => None,
                        Ok(Ok(n)) => Some(buf[..n].to_vec()),
                        Ok(Err(_)) => None,
                        Err(_) => Some(vec![]), // timeout, continue
                    }
                } else {
                    break;
                }
            };

            match data {
                Some(bytes) if !bytes.is_empty() => {
                    let _ = app.emit(&format!("pty-output-{}", server_id_clone), bytes);
                }
                Some(_) => continue, // timeout with empty
                None => break,
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn write_pty(
    pty_sessions: State<'_, PtySessionManager>,
    server_id: String,
    data: Vec<u8>,
) -> CmdResult<()> {
    let mut sessions = pty_sessions.lock().await;
    if let Some(pty) = sessions.get_mut(&server_id) {
        pty.write(&data).await.map_err(map_err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn resize_pty(
    pty_sessions: State<'_, PtySessionManager>,
    server_id: String,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
    let mut sessions = pty_sessions.lock().await;
    if let Some(pty) = sessions.get_mut(&server_id) {
        pty.resize(cols, rows).await.map_err(map_err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn close_pty(
    pty_sessions: State<'_, PtySessionManager>,
    server_id: String,
) -> CmdResult<()> {
    let mut sessions = pty_sessions.lock().await;
    sessions.remove(&server_id);
    Ok(())
}
