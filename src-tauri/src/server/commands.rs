use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::events::Emitter;
use crate::server::model::{AuthType, CreateServer, Server, UpdateServer};
use crate::server::monitor::SharedServerMonitor;
use crate::server::service;
use crate::session::{PtySessionManager, SessionManager};
use chrono::Utc;
use std::sync::Arc;
use tauri::{AppHandle, State};
use uuid::Uuid;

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
    let jump_server_id = data.jump_server_id.clone().filter(|id| !id.is_empty());
    service::check_jump(pool.inner(), None, jump_server_id.as_deref()).await?;

    let auth_type_str = match data.auth_type {
        AuthType::Key => "key",
        AuthType::Password => "password",
    };

    let (ssh_key_encrypted, password_encrypted) = service::credentials(&data)?;
    let ssh_key_encrypted =
        ssh_key_encrypted.and_then(|key| service::stash(&service::key_account(&id), key));
    let password_encrypted = password_encrypted
        .and_then(|password| service::stash(&service::password_account(&id), password));

    sqlx::query(
        r#"INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, password_encrypted, jump_server_id, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&id)
    .bind(&data.name)
    .bind(&data.host)
    .bind(port)
    .bind(&data.username)
    .bind(auth_type_str)
    .bind(&ssh_key_encrypted)
    .bind(&password_encrypted)
    .bind(&jump_server_id)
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
        monitored: true,
        jump_server_id,
        created_at: now,
    })
}

#[tauri::command]
pub async fn delete_server(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    let behind = service::behind(pool.inner(), &id).await?;
    if !behind.is_empty() {
        let names: Vec<&str> = behind.iter().map(|s| s.name.as_str()).collect();
        return Err(format!("This is the jump server of {}. Change that first.", names.join(", ")));
    }
    let copied: Vec<String> = sqlx::query_scalar("SELECT name FROM projects WHERE backup_copy_to = ? ORDER BY name")
        .bind(&id)
        .fetch_all(pool.inner())
        .await
        .map_err(map_err)?;
    if !copied.is_empty() {
        return Err(format!("The backups of {} are copied to this server. Change that first.", copied.join(", ")));
    }
    // The others would be told a list of servers without it, and shut it out.
    if let Some(cluster) = crate::cluster::setup::repository::cluster_with(pool.inner(), &id).await? {
        return Err(format!("This server belongs to the cluster {cluster}. Remove it from the cluster first, or delete the cluster from this app."));
    }
    if crate::vpn::repository::of_server(pool.inner(), &id).await?.is_some() {
        return Err("This server is a VPN gateway. Remove the gateway first, on the VPN tab of the server.".to_string());
    }
    if let Ok(server) = service::find(pool.inner(), &id).await {
        service::forget_host_key(&server).await;
    }
    sqlx::query("DELETE FROM servers WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    service::forget(&id);
    Ok(())
}

#[tauri::command]
pub async fn update_server(
    pool: State<'_, DbPool>,
    monitor: State<'_, SharedServerMonitor>,
    data: UpdateServer,
) -> CmdResult<Server> {
    let existing = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&data.id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;
    let jump_server_id = data.jump_server_id.filter(|id| !id.is_empty());
    service::check_jump(pool.inner(), Some(&data.id), jump_server_id.as_deref()).await?;

    let auth_type_str = match data.auth_type {
        AuthType::Key => "key",
        AuthType::Password => "password",
    };

    let key_account = service::key_account(&data.id);
    let password_account = service::password_account(&data.id);

    // A new value goes to the keychain; without one the stored credential stays as it is.
    let ssh_key_encrypted = match data.ssh_private_key.as_deref() {
        Some(key) if !key.is_empty() => service::stash(
            &key_account,
            service::encode_ssh_key(key, data.key_passphrase.as_deref())?,
        ),
        _ => existing.ssh_key_encrypted,
    };

    let password_encrypted = match data.password.as_deref() {
        Some(pwd) if !pwd.is_empty() => service::stash(&password_account, pwd.as_bytes().to_vec()),
        _ => existing.password_encrypted,
    };

    match data.auth_type {
        AuthType::Key if !service::has_secret(&key_account, &ssh_key_encrypted) => {
            return Err("SSH private key is required".to_string())
        }
        AuthType::Password if !service::has_secret(&password_account, &password_encrypted) => {
            return Err("Password is required".to_string())
        }
        _ => {}
    }

    sqlx::query("UPDATE servers SET name = ?, host = ?, port = ?, username = ?, auth_type = ?, ssh_key_encrypted = ?, password_encrypted = ?, jump_server_id = ? WHERE id = ?")
        .bind(&data.name)
        .bind(&data.host)
        .bind(data.port)
        .bind(&data.username)
        .bind(auth_type_str)
        .bind(&ssh_key_encrypted)
        .bind(&password_encrypted)
        .bind(&jump_server_id)
        .bind(&data.id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    monitor.look_again(&data.id).await;
    for server in service::behind(pool.inner(), &data.id).await? {
        monitor.look_again(&server.id).await;
    }

    Ok(Server {
        id: data.id,
        name: data.name,
        host: data.host,
        port: data.port,
        username: data.username,
        auth_type: auth_type_str.to_string(),
        ssh_key_encrypted,
        password_encrypted,
        monitored: existing.monitored,
        jump_server_id,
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
    let conn = service::ssh_connect(&server).await?;
    conn.test_connection().await.map_err(map_err)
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
    let mut session = service::ssh_session(&server).await?;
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
    if sessions.get(&server_id).is_some_and(|session| session.is_closed()) {
        sessions.remove(&server_id);
    }
    if let Some(session) = sessions.get_mut(&server_id) {
        return match session.send_command(&command).await {
            Ok(output) => Ok(output),
            Err(e) => {
                sessions.remove(&server_id);
                // Never sent a second time: it may have run, or still be running.
                Err(format!("{e}. The command may have run on the server, so it was not sent again."))
            }
        };
    }
    drop(sessions);
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found. Use 'connect' first.".to_string())?;
    let conn = service::ssh_connect(&server).await?;
    conn.execute(&format!("export TERM=xterm && {}", command))
        .await
        .map_err(map_err)
}

// PTY commands live here because they need server credentials

/// Carries a terminal's output to the window until it is closed there or ends by itself.
async fn stream_pty(pty_sessions: PtySessionManager, emitter: Emitter, session_id: String) {
    let mut buf = [0u8; 4096];
    loop {
        let data = {
            let mut sessions = pty_sessions.lock().await;
            let Some(pty) = sessions.get_mut(&session_id) else {
                return;
            };
            match pty.read(&mut buf).await {
                Ok(n) => buf[..n].to_vec(),
                Err(_) => {
                    sessions.remove(&session_id);
                    break;
                }
            }
        };
        if data.is_empty() {
            tokio::time::sleep(tokio::time::Duration::from_millis(5)).await;
        } else {
            emitter.emit_json(&format!("pty-output-{session_id}"), serde_json::json!(data));
        }
    }
    // Without this the window keeps showing a dead terminal as connected.
    emitter.emit_json(&format!("pty-exit-{session_id}"), serde_json::Value::Null);
}

#[tauri::command]
pub async fn start_pty(
    app: AppHandle,
    pool: State<'_, DbPool>,
    pty_sessions: State<'_, PtySessionManager>,
    session_id: String,
    server_id: String,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
    {
        let mut sessions = pty_sessions.lock().await;
        sessions.remove(&session_id);
    }
    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or("Server not found")?;
    let session = service::ssh_session_long_lived(&server).await?;
    let pty = session.start_pty_shell(cols, rows).await.map_err(map_err)?;
    {
        let mut sessions = pty_sessions.lock().await;
        sessions.insert(session_id.clone(), pty);
    }
    let emitter: Emitter = Arc::new(app);
    tokio::spawn(stream_pty(pty_sessions.inner().clone(), emitter, session_id));
    Ok(())
}

#[tauri::command]
pub async fn write_pty(
    pty_sessions: State<'_, PtySessionManager>,
    session_id: String,
    data: Vec<u8>,
) -> CmdResult<()> {
    let mut sessions = pty_sessions.lock().await;
    if let Some(pty) = sessions.get_mut(&session_id) {
        pty.write(&data).await.map_err(map_err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn resize_pty(
    pty_sessions: State<'_, PtySessionManager>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
    let mut sessions = pty_sessions.lock().await;
    if let Some(pty) = sessions.get_mut(&session_id) {
        pty.resize(cols, rows).await.map_err(map_err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn close_pty(
    pty_sessions: State<'_, PtySessionManager>,
    session_id: String,
) -> CmdResult<()> {
    let mut sessions = pty_sessions.lock().await;
    sessions.remove(&session_id);
    Ok(())
}
