use crate::db::DbPool;
use crate::secrets;
use crate::server::model::{AuthType, CreateServer, Server};
use crate::ssh::{Login, SshConnection, SshSession, Target};
use std::sync::OnceLock;

pub fn encode_ssh_key(key: &str, passphrase: Option<&str>) -> Result<Vec<u8>, String> {
    let decoded = russh_keys::decode_secret_key(key, passphrase)
        .map_err(|e| format!("Invalid SSH key: {}", e))?;
    let mut buf = Vec::new();
    russh_keys::encode_pkcs8_pem(&decoded, &mut buf)
        .map_err(|e| format!("Failed to encode key: {}", e))?;
    Ok(buf)
}

/// The SSH key and the password.
type Credentials = (Option<Vec<u8>>, Option<Vec<u8>>);

/// The credentials of a new server. A field left empty in the form counts as not given.
pub fn credentials(data: &CreateServer) -> Result<Credentials, String> {
    let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    let key = given(&data.ssh_private_key)
        .map(|key| encode_ssh_key(&key, data.key_passphrase.as_deref()))
        .transpose()?;
    let password = given(&data.password).map(String::into_bytes);
    match data.auth_type {
        AuthType::Key if key.is_none() => Err("SSH private key is required for key authentication".to_string()),
        AuthType::Password if password.is_none() => Err("Password is required for password authentication".to_string()),
        _ => Ok((key, password)),
    }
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

pub fn read_secret(account: &str, column: &Option<Vec<u8>>, missing: &str) -> Result<String, String> {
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
    // It holds the credentials in plain text.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o600));
    }

    for server in servers {
        if let Some(key) = &server.ssh_key_encrypted {
            if moved(&key_account(&server.id), key) {
                let cleared = sqlx::query("UPDATE servers SET ssh_key_encrypted = NULL WHERE id = ?")
                    .bind(&server.id)
                    .execute(pool)
                    .await;
                if let Err(e) = cleared {
                    eprintln!("A credential of {} is still in the database: {e}", server.name);
                }
            }
        }
        if let Some(password) = &server.password_encrypted {
            if moved(&password_account(&server.id), password) {
                let cleared = sqlx::query("UPDATE servers SET password_encrypted = NULL WHERE id = ?")
                    .bind(&server.id)
                    .execute(pool)
                    .await;
                if let Err(e) = cleared {
                    eprintln!("A credential of {} is still in the database: {e}", server.name);
                }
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

/// More than this many servers in a row is a circle.
const MAX_JUMPS: usize = 4;

static SERVERS: OnceLock<DbPool> = OnceLock::new();

/// Called once at startup. A connection only gets the server it goes to, so the jump server in
/// front of it is looked up here.
pub fn init(pool: DbPool) {
    let _ = SERVERS.set(pool);
}

async fn jump_of(server: &Server) -> Result<Option<Server>, String> {
    let Some(id) = &server.jump_server_id else { return Ok(None) };
    let pool = SERVERS.get().ok_or("The list of servers is not open yet")?;
    find(pool, id)
        .await
        .map(Some)
        .map_err(|_| format!("The jump server of {} no longer exists", server.name))
}

/// Private addresses repeat between networks: behind a jump server, a host is remembered
/// together with it.
fn known_name(host: &str, jump: Option<&Server>) -> String {
    match jump {
        Some(jump) => format!("{host}@{}:{}", jump.host, jump.port),
        None => host.to_string(),
    }
}

async fn connect(server: &Server, long_lived: bool, depth: usize) -> Result<SshSession, String> {
    if depth > MAX_JUMPS {
        return Err("The jump servers go round in a circle".to_string());
    }
    let jump = jump_of(server).await?;
    let via = match &jump {
        Some(jump) => Some(
            Box::pin(connect(jump, long_lived, depth + 1))
                .await
                .map_err(|e| format!("Jump server {}: {e}", jump.name))?,
        ),
        None => None,
    };
    let credential = credential(server)?;
    let target = Target {
        host: &server.host,
        port: server.port as u16,
        username: &server.username,
        known_as: &known_name(&server.host, jump.as_ref()),
    };
    let login = match &credential {
        Credential::Password(password) => Login::Password(password),
        Credential::Key(key) => Login::Key(key),
    };
    SshSession::connect(target, login, long_lived, via)
        .await
        .map_err(|e| e.to_string())
}

/// For commands that run to their end. They may say nothing for a long time (a build, a migration),
/// so silence must not end the connection: it keeps itself alive.
pub async fn ssh_connect(server: &Server) -> Result<SshConnection, String> {
    connect(server, true, 0).await.map(SshConnection::from)
}

pub async fn ssh_session(server: &Server) -> Result<SshSession, String> {
    connect(server, false, 0).await
}

/// A session for tunnels and terminals: it keeps itself alive while idle.
pub async fn ssh_session_long_lived(server: &Server) -> Result<SshSession, String> {
    connect(server, true, 0).await
}

/// The server's host key is forgotten, so adding it again starts fresh.
pub async fn forget_host_key(server: &Server) {
    let jump = jump_of(server).await.ok().flatten();
    crate::ssh::known_hosts::forget(&known_name(&server.host, jump.as_ref()), server.port as u16);
}

/// Refuses a jump server that is the server itself or is reached through it.
pub async fn check_jump(pool: &DbPool, server_id: Option<&str>, jump_id: Option<&str>) -> Result<(), String> {
    let mut next = jump_id.map(str::to_string);
    let mut steps = 0;
    while let Some(id) = next {
        steps += 1;
        if Some(id.as_str()) == server_id || steps > MAX_JUMPS {
            return Err("The jump servers would go round in a circle".to_string());
        }
        next = find(pool, &id).await.map_err(|_| "The jump server no longer exists")?.jump_server_id;
    }
    Ok(())
}

/// The servers that are reached through this one.
pub async fn behind(pool: &DbPool, server_id: &str) -> Result<Vec<Server>, String> {
    sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE jump_server_id = ? ORDER BY name")
        .bind(server_id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())
}

pub async fn find(pool: &DbPool, id: &str) -> Result<Server, String> {
    sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Server not found".to_string())
}

#[cfg(test)]
#[path = "../../tests/unit/server/service.rs"]
mod tests;
