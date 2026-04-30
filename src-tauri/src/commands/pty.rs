use crate::db::DbPool;
use crate::models::Server;
use crate::session::PtySessionManager;
use crate::ssh::SshSession;
use tauri::{AppHandle, Emitter, State};

use super::{map_err, CmdResult};

#[tauri::command]
pub async fn start_pty(
    app: AppHandle,
    pool: State<'_, DbPool>,
    pty_sessions: State<'_, PtySessionManager>,
    server_id: String,
    cols: u32,
    rows: u32,
) -> CmdResult<()> {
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

    let pty_sessions_clone = pty_sessions.inner().clone();
    let server_id_clone = server_id.clone();

    tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            let data = {
                let mut sessions = pty_sessions_clone.lock().await;
                if let Some(pty) = sessions.get_mut(&server_id_clone) {
                    match pty.read(&mut buf).await {
                        Ok(0) => Some(vec![]),
                        Ok(n) => Some(buf[..n].to_vec()),
                        Err(_) => None,
                    }
                } else {
                    break;
                }
            };
            // Lock released here — write_pty can acquire it

            match data {
                Some(bytes) if !bytes.is_empty() => {
                    let _ = app.emit(&format!("pty-output-{}", server_id_clone), bytes);
                }
                Some(_) => {
                    // Timeout with no data — yield briefly to let writes through
                    tokio::time::sleep(tokio::time::Duration::from_millis(5)).await;
                    continue;
                }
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
