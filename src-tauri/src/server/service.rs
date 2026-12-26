use crate::db::DbPool;
use crate::secrets;
use crate::server::model::Server;
use crate::ssh::{SshConnection, SshSession};

pub fn encode_ssh_key(key: &str, passphrase: Option<&str>) -> Result<Vec<u8>, String> {
    let decoded = russh_keys::decode_secret_key(key, passphrase)
        .map_err(|e| format!("Invalid SSH key: {}", e))?;
    let mut buf = Vec::new();
    russh_keys::encode_pkcs8_pem(&decoded, &mut buf)
        .map_err(|e| format!("Failed to encode key: {}", e))?;
    Ok(buf)
}

pub fn key_account(server_id: &str) -> String {
    format!("server:{server_id}:key")
}

pub fn password_account(server_id: &str) -> String {
    format!("server:{server_id}:password")
}

/// Puts a credential in the OS keychain. Returns what the database column must hold: nothing
/// when the keychain took it, the value itself when there is no keychain on this machine.
pub fn stash(account: &str, value: Vec<u8>) -> Option<Vec<u8>> {
    match secrets::set(account, &value) {
        Ok(()) => None,
        Err(_) => {
            let _ = secrets::delete(account);
            Some(value)
        }
    }
}

pub fn has_secret(account: &str, column: &Option<Vec<u8>>) -> bool {
    column.is_some() || matches!(secrets::get(account), Ok(Some(_)))
}

fn read_secret(account: &str, column: &Option<Vec<u8>>, missing: &str) -> Result<String, String> {
    let bytes = match secrets::get(account) {
        Ok(Some(bytes)) => bytes,
        _ => column.clone().ok_or_else(|| missing.to_string())?,
    };
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub fn forget(server_id: &str) {
    let _ = secrets::delete(&key_account(server_id));
    let _ = secrets::delete(&password_account(server_id));
}

/// Moves credentials that older versions kept in the database into the keychain. A row is only
/// cleared after its value was read back from the keychain, and the database file is copied
/// first, so a keychain that misbehaves cannot lose a key.
pub async fn migrate_credentials(pool: &DbPool, db_path: &std::path::Path) {
    let servers = match sqlx::query_as::<_, Server>(
        "SELECT * FROM servers WHERE ssh_key_encrypted IS NOT NULL OR password_encrypted IS NOT NULL",
    )
    .fetch_all(pool)
    .await
    {
        Ok(servers) if !servers.is_empty() => servers,
        _ => return,
    };
    if !secrets::available() {
        return;
    }

    let backup = db_path.with_extension("db.before-keychain");
    if !backup.exists() && std::fs::copy(db_path, &backup).is_err() {
        return;
    }

    for server in servers {
        if let Some(key) = &server.ssh_key_encrypted {
            if moved(&key_account(&server.id), key) {
                let _ = sqlx::query("UPDATE servers SET ssh_key_encrypted = NULL WHERE id = ?")
                    .bind(&server.id)
                    .execute(pool)
                    .await;
            }
        }
        if let Some(password) = &server.password_encrypted {
            if moved(&password_account(&server.id), password) {
                let _ = sqlx::query("UPDATE servers SET password_encrypted = NULL WHERE id = ?")
                    .bind(&server.id)
                    .execute(pool)
                    .await;
            }
        }
    }
}

fn moved(account: &str, value: &[u8]) -> bool {
    secrets::set(account, value).is_ok()
        && matches!(secrets::get(account), Ok(Some(stored)) if stored == value)
}

enum Credential {
    Key(String),
    Password(String),
}

fn credential(server: &Server) -> Result<Credential, String> {
    match server.auth_type.as_str() {
        "password" => read_secret(
            &password_account(&server.id),
            &server.password_encrypted,
            "Password not found",
        )
        .map(Credential::Password),
        _ => read_secret(
            &key_account(&server.id),
            &server.ssh_key_encrypted,
            "SSH key not found",
        )
        .map(Credential::Key),
    }
}

/// Reads the credential, which may make the keychain ask the person. Blocks until answered.
pub fn credential_ready(server: &Server) -> Result<(), String> {
    credential(server).map(|_| ())
}

pub async fn ssh_connect(server: &Server) -> Result<SshConnection, String> {
    let port = server.port as u16;
    match credential(server)? {
        Credential::Password(password) => {
            SshConnection::connect_with_password(&server.host, port, &server.username, &password)
                .await
                .map_err(|e| e.to_string())
        }
        Credential::Key(key) => {
            SshConnection::connect_with_key(&server.host, port, &server.username, &key)
                .await
                .map_err(|e| e.to_string())
        }
    }
}

pub async fn ssh_session(server: &Server) -> Result<SshSession, String> {
    let port = server.port as u16;
    match credential(server)? {
        Credential::Password(password) => {
            SshSession::connect_with_password(&server.host, port, &server.username, &password)
                .await
                .map_err(|e| e.to_string())
        }
        Credential::Key(key) => {
            SshSession::connect_with_key(&server.host, port, &server.username, &key)
                .await
                .map_err(|e| e.to_string())
        }
    }
}

/// A session for tunnels and terminals: it keeps itself alive while idle.
pub async fn ssh_session_long_lived(server: &Server) -> Result<SshSession, String> {
    let port = server.port as u16;
    match credential(server)? {
        Credential::Password(password) => SshSession::connect_long_lived_with_password(
            &server.host,
            port,
            &server.username,
            &password,
        )
        .await
        .map_err(|e| e.to_string()),
        Credential::Key(key) => {
            SshSession::connect_long_lived_with_key(&server.host, port, &server.username, &key)
                .await
                .map_err(|e| e.to_string())
        }
    }
}

pub async fn find(pool: &DbPool, id: &str) -> Result<Server, String> {
    sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Server not found".to_string())
}
