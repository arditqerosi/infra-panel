//! What a copy is: one encrypted file with the state and all that a restore needs to know.

use crate::backup::copies::{part, private_file, too_many, Place};
use crate::backup::service::{file_name, relative, Backup, Reason, KEEP, STATE};
use crate::cluster::setup::remote::Machine;
use crate::error::map_err;
use crate::secrets;
use age::secrecy::ExposeSecret;
use age::x25519::Identity;
use chrono::{DateTime, Utc};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use tokio::io::AsyncWriteExt;

/// The folders of a copy, where a backup has its service and its database.
pub(super) const SERVICE: &str = "cluster";
pub(super) const NAME: &str = "state";

/// Not next to the backups of the databases: those are listed and thinned out on their own.
pub(super) fn folder_of(cluster_id: &str) -> String {
    format!("{cluster_id}-state")
}

/// What the copies of this cluster are encrypted with.
pub fn key_account(cluster_id: &str) -> String {
    format!("cluster:{cluster_id}:state-key")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CopiedNode {
    /// As the cluster names it.
    pub name: String,
    pub address: String,
}

/// No `Debug`: it holds the join key.
#[derive(Clone, Serialize, Deserialize)]
pub struct About {
    /// The state is useless without the join key of its time.
    pub token: String,
    pub nodes: Vec<CopiedNode>,
}

/// The length of what is said about the state, that itself as JSON, and the state.
fn seal(about: &About, state: &[u8], key: &Identity) -> Result<Vec<u8>, String> {
    let head = serde_json::to_vec(about).map_err(map_err)?;
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&(head.len() as u32).to_le_bytes()).and_then(|_| packed.write_all(&head)).and_then(|_| packed.write_all(state)).map_err(map_err)?;
    age::encrypt(&key.to_public(), &packed.finish().map_err(map_err)?).map_err(map_err)
}

fn unseal(file: &[u8], key: &Identity) -> Result<(About, Vec<u8>), String> {
    let packed = age::decrypt(key, file).map_err(|e| format!("The copy cannot be opened with the key in the keychain: {e}"))?;
    let mut all = Vec::new();
    GzDecoder::new(packed.as_slice()).read_to_end(&mut all).map_err(map_err)?;
    let damaged = || "The copy is damaged".to_string();
    let (length, rest) = all.split_first_chunk::<4>().ok_or_else(damaged)?;
    let (head, state) = rest.split_at_checked(u32::from_le_bytes(*length) as usize).ok_or_else(damaged)?;
    Ok((serde_json::from_slice(head).map_err(|_| damaged())?, state.to_vec()))
}

fn saved_key(cluster_id: &str) -> Result<Option<Identity>, String> {
    secrets::get_string(&key_account(cluster_id))?.map(|text| text.parse().map_err(|_| "The key of the copies in the keychain is damaged".to_string())).transpose()
}

/// Two copies that start at the same time must not make two keys.
fn key(cluster_id: &str) -> Result<Identity, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().map_err(map_err)?;
    if let Some(key) = saved_key(cluster_id)? {
        return Ok(key);
    }
    let new = Identity::generate();
    secrets::set(&key_account(cluster_id), new.to_string().expose_secret().as_bytes())?;
    Ok(new)
}

async fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let half = part(path);
    let written = async {
        let mut file = private_file(&half).await?;
        file.write_all(bytes).await?;
        file.sync_all().await?;
        tokio::fs::rename(&half, path).await
    }
    .await;
    if written.is_err() {
        let _ = tokio::fs::remove_file(&half).await;
    }
    written.map_err(|e| format!("{}: {e}", path.display()))
}

/// Copies the state from this control server to this computer.
pub async fn make(root: &Path, cluster_id: &str, name: &str, machine: &Machine, reason: Reason) -> Result<(), String> {
    if !machine.api_ready().await? {
        return Err(format!("{} does not run the cluster now", machine.server.name));
    }
    let nodes = machine.nodes().await?.into_iter().map(|n| CopiedNode { name: n.name, address: n.address }).collect();
    let (token, state) = machine.state().await?;
    let id = cluster_id.to_string();
    let sealed = tokio::task::spawn_blocking(move || {
        let (about, key) = (About { token, nodes }, key(&id)?);
        let sealed = seal(&about, &state, &key)?;
        // Read once from the start, so that what is kept can be opened again.
        if unseal(&sealed, &saved_key(&id)?.ok_or("The key of the copy was not saved")?)?.1 != state {
            return Err("The copy differs from the state".to_string());
        }
        Ok(sealed)
    });
    let sealed = sealed.await.map_err(map_err)??;
    let folder = folder_of(cluster_id);
    write(&root.join(relative(&folder, SERVICE, NAME, &file_name(STATE, reason))?), &sealed).await.map_err(|e| format!("{name}: {e}"))?;
    let here = Place::Local(root.to_path_buf());
    for old in too_many(&here.list(&folder).await?, Reason::BeforeChange.as_str(), KEEP) {
        let _ = here.delete(&folder, SERVICE, NAME, &old.file).await;
    }
    here.thin_out(&folder).await;
    Ok(())
}

pub(super) async fn open(root: &Path, cluster_id: &str, file: &str) -> Result<(About, Vec<u8>), String> {
    let path = root.join(relative(&folder_of(cluster_id), SERVICE, NAME, file)?);
    let sealed = tokio::fs::read(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
    let id = cluster_id.to_string();
    tokio::task::spawn_blocking(move || unseal(&sealed, &saved_key(&id)?.ok_or("The key of the copies is not in the keychain, so they cannot be opened")?)).await.map_err(map_err)?
}

fn made_at(backup: &Backup) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&backup.at).ok().map(|at| at.to_utc())
}

pub async fn newest(root: &Path, cluster_id: &str) -> Option<DateTime<Utc>> {
    Place::Local(root.to_path_buf()).list(&folder_of(cluster_id)).await.ok()?.iter().filter_map(made_at).max()
}

/// Whether a change of the servers that began at `since` has its copy.
pub async fn has_copy_since(root: &Path, cluster_id: &str, since: &str) -> bool {
    let Ok(since) = DateTime::parse_from_rfc3339(since) else { return false };
    let all = Place::Local(root.to_path_buf()).list(&folder_of(cluster_id)).await.unwrap_or_default();
    all.iter().any(|b| b.reason == Reason::BeforeChange.as_str() && made_at(b).is_some_and(|at| at >= since))
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/state/copy.rs"]
mod tests;
