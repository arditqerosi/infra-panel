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

pub async fn ssh_connect(server: &Server) -> Result<SshConnection, String> {
    match server.auth_type.as_str() {
        "password" => {
            let password = String::from_utf8(
                server.password_encrypted.clone().ok_or("Password not found")?,
            )
            .map_err(|e| e.to_string())?;
            SshConnection::connect_with_password(
                &server.host,
                server.port as u16,
                &server.username,
                &password,
            )
            .await
            .map_err(|e| e.to_string())
        }
        _ => {
            let ssh_key = String::from_utf8(
                server.ssh_key_encrypted.clone().ok_or("SSH key not found")?,
            )
            .map_err(|e| e.to_string())?;
            SshConnection::connect_with_key(
                &server.host,
                server.port as u16,
                &server.username,
                &ssh_key,
            )
            .await
            .map_err(|e| e.to_string())
        }
    }
}

pub async fn ssh_session(server: &Server) -> Result<SshSession, String> {
    match server.auth_type.as_str() {
        "password" => {
            let password = String::from_utf8(
                server.password_encrypted.clone().ok_or("Password not found")?,
            )
            .map_err(|e| e.to_string())?;
            SshSession::connect_with_password(
                &server.host,
                server.port as u16,
                &server.username,
                &password,
            )
            .await
            .map_err(|e| e.to_string())
        }
        _ => {
            let ssh_key = String::from_utf8(
                server.ssh_key_encrypted.clone().ok_or("SSH key not found")?,
            )
            .map_err(|e| e.to_string())?;
            SshSession::connect_with_key(
                &server.host,
                server.port as u16,
                &server.username,
                &ssh_key,
            )
            .await
            .map_err(|e| e.to_string())
        }
    }
}
