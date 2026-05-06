use crate::db::DbPool;
use crate::models::{AuthType, CreateServer, Server, UpdateServer};
use crate::session::SessionManager;
use crate::ssh::{SshConnection, SshSession};
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

use super::{map_err, CmdResult};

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

    let ssh_key_encrypted = if let Some(ref key) = data.ssh_private_key {
        let passphrase = data.key_passphrase.as_deref();
        // Decrypt key with passphrase to validate, then store decrypted
        let decoded = russh_keys::decode_secret_key(key, passphrase)
            .map_err(|e| format!("Invalid SSH key: {}", e))?;
        let mut buf = Vec::new();
        russh_keys::encode_pkcs8_pem(&decoded, &mut buf)
            .map_err(|e| format!("Failed to encode key: {}", e))?;
        Some(buf)
    } else {
        None
    };
    let password_encrypted = data.password.map(|p| p.as_bytes().to_vec());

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
            let passphrase = data.key_passphrase.as_deref();
            let decoded = russh_keys::decode_secret_key(key, passphrase)
                .map_err(|e| format!("Invalid SSH key: {}", e))?;
            let mut buf = Vec::new();
            russh_keys::encode_pkcs8_pem(&decoded, &mut buf)
                .map_err(|e| format!("Failed to encode key: {}", e))?;
            Some(buf)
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
            let password = server.password_encrypted.ok_or("Password not found")?;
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
            let ssh_key = server.ssh_key_encrypted.ok_or("SSH key not found")?;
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
        match session.send_command(&command).await {
            Ok(output) => return Ok(output),
            Err(_) => {
                // Session stale — evict so we fall through to fresh connection
                sessions.remove(&server_id);
            }
        }
    }

    drop(sessions);

    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found. Use 'connect' first.".to_string())?;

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

    let cmd = format!("export TERM=xterm && {}", command);
    let output = conn.execute(&cmd).await.map_err(map_err)?;
    Ok(output)
}
