//! The keys that may sign in as the user this app signs in with.

use crate::audit;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::server::model::Server;
use crate::server::service::{self, key_account, read_secret};
use crate::ssh::SshSession;
use serde::Serialize;
use tauri::State;

const FILE: &str = ".ssh/authorized_keys";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SignInKey {
    pub fingerprint: String,
    pub kind: String,
    pub comment: String,
    /// The key this app signs in with.
    pub ours: bool,
}

/// The key of a line, which may have options before it.
fn parse(line: &str) -> Option<russh_keys::ssh_key::PublicKey> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    russh_keys::ssh_key::PublicKey::from_openssh(line).ok().or_else(|| {
        // Options can hold spaces inside quotes, so the start of the key is searched.
        line.match_indices(' ')
            .map(|(at, _)| line[at..].trim_start())
            .filter(|rest| ["ssh-", "ecdsa-", "sk-"].iter().any(|kind| rest.starts_with(kind)))
            .find_map(|rest| russh_keys::ssh_key::PublicKey::from_openssh(rest).ok())
    })
}

fn fingerprint(key: &russh_keys::ssh_key::PublicKey) -> String {
    key.fingerprint(russh_keys::ssh_key::HashAlg::Sha256).to_string()
}

fn list(text: &str, ours: Option<&str>) -> Vec<SignInKey> {
    text.lines()
        .filter_map(parse)
        .map(|key| {
            let fingerprint = fingerprint(&key);
            SignInKey { ours: ours == Some(fingerprint.as_str()), kind: key.algorithm().to_string(), comment: key.comment().to_string(), fingerprint }
        })
        .collect()
}

fn with_key(text: &str, line: &str) -> Result<String, String> {
    let line = line.trim();
    if line.contains("PRIVATE KEY") {
        return Err("This is the private half of a key. It must stay with its owner: paste the public one, from the file that ends in .pub.".to_string());
    }
    if line.lines().count() != 1 {
        return Err("Paste one public key, on one line".to_string());
    }
    let key = russh_keys::ssh_key::PublicKey::from_openssh(line).map_err(|_| "This is not a public SSH key. It starts with ssh-ed25519, ssh-rsa or ecdsa-.")?;
    if text.lines().filter_map(parse).any(|known| known.key_data() == key.key_data()) {
        return Err("This key can already sign in".to_string());
    }
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    Ok(format!("{text}{gap}{line}\n"))
}

fn without_key(text: &str, gone: &str, ours: Option<&str>, by_password: bool) -> Result<String, String> {
    if ours == Some(gone) {
        return Err("This app signs in with this key: without it the app could not get in any more.".to_string());
    }
    if !by_password && ours.is_none() {
        return Err("The app cannot tell which key it uses itself, so it does not remove any.".to_string());
    }
    let left: String = text
        .split_inclusive('\n')
        .filter(|line| parse(line).is_none_or(|key| fingerprint(&key) != gone))
        .collect();
    if left == text {
        return Err("The key is no longer there".to_string());
    }
    Ok(left)
}

fn own_fingerprint(server: &Server) -> Option<String> {
    if server.auth_type == "password" {
        return None;
    }
    let pem = read_secret(&key_account(&server.id), &server.ssh_key_encrypted, "SSH key not found").ok()?;
    let key = russh_keys::decode_secret_key(&pem, None).ok()?;
    Some(key.public_key().fingerprint(russh_keys::HashAlg::Sha256).to_string())
}

pub(crate) async fn read(session: &SshSession) -> Result<String, String> {
    let output = session.execute_full(&format!("cd && {{ [ ! -e {FILE} ] || cat {FILE}; }}")).await.map_err(map_err)?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    Ok(output.stdout)
}

/// Replaces the file in one step: a half-written one would lock everybody out. The write only
/// happens when the file is still what the change was made from.
pub(crate) async fn write(session: &SshSession, old: &str, new: &str) -> Result<(), String> {
    let script = format!(
        r#"cd && umask 077 && mkdir -p .ssh && file=$(readlink -f {FILE} 2>/dev/null || echo {FILE}) && {{ [ -e "$file" ] || : > "$file"; }} \
&& cp -p "$file" "$file.new" && cat > "$file.new" && [ "$(wc -c < "$file.new")" -eq {} ] && [ "$(wc -c < "$file")" -eq {} ] \
&& mv -f "$file.new" "$file" || {{ rm -f "$file.new"; echo 'The keys were not changed: the file could not be written, or something else changed it.' >&2; exit 1; }}"#,
        new.len(),
        old.len()
    );
    let output = session.execute_with_input(&script, new.as_bytes()).await.map_err(map_err)?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    Ok(())
}

async fn open(pool: &DbPool, server_id: &str) -> Result<(Server, SshSession), String> {
    let server = service::find(pool, server_id).await?;
    let session = service::ssh_session(&server).await?;
    Ok((server, session))
}

#[tauri::command]
pub async fn list_sign_in_keys(pool: State<'_, DbPool>, server_id: String) -> CmdResult<Vec<SignInKey>> {
    let (server, session) = open(pool.inner(), &server_id).await?;
    Ok(list(&read(&session).await?, own_fingerprint(&server).as_deref()))
}

#[tauri::command]
pub async fn add_sign_in_key(pool: State<'_, DbPool>, server_id: String, key: String) -> CmdResult<()> {
    let (_, session) = open(pool.inner(), &server_id).await?;
    let old = read(&session).await?;
    let new = with_key(&old, &key)?;
    let result = write(&session, &old, &new).await;
    let name = parse(&key).map(|key| format!("{} {}", fingerprint(&key), key.comment())).unwrap_or_default();
    audit::record(pool.inner(), "server", &server_id, "add-ssh-key", name.trim(), None, &result).await;
    result
}

#[tauri::command]
pub async fn delete_sign_in_key(pool: State<'_, DbPool>, server_id: String, fingerprint: String) -> CmdResult<()> {
    let (server, session) = open(pool.inner(), &server_id).await?;
    let old = read(&session).await?;
    let new = without_key(&old, &fingerprint, own_fingerprint(&server).as_deref(), server.auth_type == "password")?;
    let result = write(&session, &old, &new).await;
    audit::record(pool.inner(), "server", &server_id, "delete-ssh-key", &fingerprint, None, &result).await;
    result
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const ANN: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ ann@laptop";
    pub const BOB: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIHUztnuTvCEQcEBEtZHSJBCe2lNLuMQVALrX+7Xh9sP bob";

    #[test]
    fn adds_and_removes_one_line_and_keeps_the_rest() {
        let text = format!("# team\nfrom=\"10.0.0.0/8\",command=\"echo ssh-x\" {ANN}\n\nnot a key");
        let keys = list(&text, None);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].comment, "ann@laptop");
        assert!(with_key(&text, ANN).unwrap_err().contains("already"));
        let both = with_key(&text, &format!(" {BOB}\n")).unwrap();
        assert_eq!(both, format!("{text}\n{BOB}\n"));

        let (ann, bob) = (keys[0].fingerprint.clone(), list(BOB, None)[0].fingerprint.clone());
        assert_eq!(without_key(&both, &bob, Some(&ann), false).unwrap(), format!("{text}\n"));
        assert!(without_key(&both, &ann, Some(&ann), false).unwrap_err().contains("This app"));
        assert!(without_key(&both, &ann, None, false).is_err());
        assert!(without_key(&both, &ann, None, true).is_ok());
        assert!(without_key(BOB, &ann, None, true).unwrap_err().contains("no longer"));
    }

    #[test]
    fn a_private_key_is_never_sent() {
        assert!(with_key("", "-----BEGIN OPENSSH PRIVATE KEY-----\nabc").unwrap_err().contains("private half"));
        assert!(with_key("", "hello").is_err());
        assert!(with_key("", &format!("{ANN}\n{BOB}")).is_err());
    }
}
