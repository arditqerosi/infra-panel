//! Makes backups and puts them back.

use super::exec::{TRANSFER, exec};
use super::files;
use super::find::{Look, Target, find};
use crate::backup::copies::{part, private_file, too_many, Place};
use crate::backup::engines::Kind;
use crate::backup::service::{self, relative, Database, Reason, KEEP};
use crate::cluster::model::Cluster;
use crate::error::map_err;
use crate::ssh::shell_quote;
use kube::Client;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// The last bytes of a complete backup, taken off again. The connection to a pod can end early
/// without an error.
pub(super) const END: &[u8] = b"\npanel-backup-is-complete\n";

/// Writes one backup and returns its file name. It only gets its name once it is complete.
pub async fn dump(client: &Client, root: &Path, cluster_id: &str, target: &Target, reason: Reason) -> Result<String, String> {
    let database = &target.database;
    let name = service::file_name(database.kind.engine().extension, reason);
    let path = root.join(relative(cluster_id, &database.service, &database.name, &name)?);
    let half = part(&path);
    let made = async {
        let mut file = private_file(&half).await.map_err(map_err)?;
        if database.kind == Kind::Seaweedfs {
            files::dump(client, target, file.into_std().await).await?;
            return tokio::fs::rename(&half, &path).await.map_err(map_err);
        }
        let script = format!("sh -c {} sh \"$1\" && printf '%s' {}", shell_quote(&database.kind.engine().dump()), shell_quote(&String::from_utf8_lossy(END)));
        exec(client, target, &script, None, &mut file, TRANSFER).await?;
        file.flush().await.map_err(map_err)?;
        take_off_the_end(&half).await?;
        tokio::fs::rename(&half, &path).await.map_err(map_err)
    }
    .await;
    if let Err(e) = made {
        let _ = tokio::fs::remove_file(&half).await;
        return Err(format!("Backup of {} ({}) failed: {e}", database.name, database.service));
    }
    Ok(name)
}

async fn take_off_the_end(path: &Path) -> Result<(), String> {
    let mut file = tokio::fs::OpenOptions::new().read(true).write(true).open(path).await.map_err(map_err)?;
    let length = file.metadata().await.map_err(map_err)?.len();
    let data = length.checked_sub(END.len() as u64).filter(|data| *data > 0).ok_or("It is not complete")?;
    file.seek(std::io::SeekFrom::Start(data)).await.map_err(map_err)?;
    let mut end = Vec::new();
    file.read_to_end(&mut end).await.map_err(map_err)?;
    if end != END {
        return Err("It is not complete".to_string());
    }
    file.set_len(data).await.map_err(map_err)?;
    file.sync_all().await.map_err(map_err)
}

/// Removes the oldest of the backups the app made by itself.
async fn thin_out(place: &Place, cluster_id: &str) {
    let Ok(all) = place.list(cluster_id).await else { return };
    for (reason, keep) in [(Reason::BeforeDeploy, KEEP), (Reason::BeforeRestore, KEEP)] {
        for old in too_many(&all, reason.as_str(), keep) {
            let _ = place.delete(cluster_id, &old.service, &old.database, &old.file).await;
        }
    }
    place.thin_out(cluster_id).await;
}

/// Backs up every database there is. One that fails does not keep the others from it, but the
/// whole is then no success.
pub async fn dump_all(client: &Client, root: &Path, cluster: &Cluster, reason: Reason, only: impl Fn(&Database) -> bool) -> Result<Look, String> {
    let look = find(client, cluster.namespace_list().as_deref()).await?;
    let mut failed = look.failed.clone();
    for target in look.targets.iter().filter(|t| only(&t.database)) {
        if let Err(e) = dump(client, root, &cluster.id, target, reason).await {
            failed.push(e);
        }
    }
    thin_out(&Place::Local(root.to_path_buf()), &cluster.id).await;
    if failed.is_empty() {
        Ok(look)
    } else {
        Err(failed.join("\n"))
    }
}

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct VolumeBackup {
    /// `namespace/name`
    pub claim: String,
    pub databases: Vec<String>,
    /// Why what is on it is not, or not all, backed up.
    pub problem: Option<String>,
}

/// Backs up the databases on these volumes. A backup is made from one pod, so it only counts for
/// the volumes of that pod: another copy of the workload can hold something else.
pub async fn dump_volumes(client: &Client, root: &Path, cluster: &Cluster, claims: &[String]) -> Result<Vec<VolumeBackup>, String> {
    let look = find(client, cluster.namespace_list().as_deref()).await?;
    let mut results = Vec::new();
    for target in look.targets.iter().filter(|t| t.claims.iter().any(|c| claims.contains(c))) {
        let name = format!("{} ({})", target.database.name, target.database.service);
        results.push((target.claims.clone(), dump(client, root, &cluster.id, target, Reason::Manual).await.map(|_| name)));
    }
    Ok(claims.iter().map(|claim| volume_backup(claim, &results)).collect())
}

fn volume_backup(claim: &str, results: &[(Vec<String>, Result<String, String>)]) -> VolumeBackup {
    let here = || results.iter().filter(|(claims, _)| claims.iter().any(|c| c == claim)).map(|(_, result)| result);
    let databases: Vec<String> = here().filter_map(|r| r.as_ref().ok().cloned()).collect();
    let failed: Vec<&str> = here().filter_map(|r| r.as_ref().err().map(String::as_str)).collect();
    let problem = if !failed.is_empty() {
        Some(failed.join("\n"))
    } else {
        databases.is_empty().then(|| "No database or file store on it that this app backs up from here. Copy what you need yourself.".to_string())
    };
    VolumeBackup { claim: claim.to_string(), databases, problem }
}

async fn feed(client: &Client, path: &Path, target: &Target, script: &str) -> Result<(), String> {
    let mut file = tokio::fs::File::open(path).await.map_err(|e| format!("{}: {e}", path.display()))?;
    let length = file.metadata().await.map_err(map_err)?.len();
    exec(client, target, script, Some((length, &mut file)), &mut tokio::io::sink(), TRANSFER).await
}

/// Whether the backup is whole, and can go into this database.
async fn check(client: &Client, path: &Path, target: &Target) -> Result<(), String> {
    match target.database.kind {
        Kind::Seaweedfs => files::check(path.to_path_buf()).await,
        kind => feed(client, path, target, &kind.engine().check()).await,
    }
}

async fn load(client: &Client, path: &Path, target: &Target) -> Result<(), String> {
    match target.database.kind {
        Kind::Seaweedfs => files::restore(client, target, path.to_path_buf()).await,
        kind => feed(client, path, target, &kind.engine().restore()).await,
    }
}

/// Puts a database back to a backup. What it holds now is backed up first; returns that file.
pub async fn restore(client: &Client, root: &Path, cluster: &Cluster, service: &str, name: &str, file: &str) -> Result<String, String> {
    let path = root.join(relative(&cluster.id, service, name, file)?);
    let look = find(client, cluster.namespace_list().as_deref()).await?;
    let target = look
        .targets
        .iter()
        .find(|t| t.database.service == service && t.database.name == name)
        .ok_or_else(|| format!("No running pod of {service} has a database {name}"))?;
    let engine = target.database.kind.engine();
    if !file.ends_with(&format!(".{}", engine.extension)) {
        return Err("The backup is of another kind of database".to_string());
    }
    check(client, &path, target).await.map_err(service::nothing_changed)?;
    let before = dump(client, root, &cluster.id, target, Reason::BeforeRestore).await?;
    let Err(error) = load(client, &path, target).await else {
        // Not earlier: the backup being restored may be one of the oldest.
        thin_out(&Place::Local(root.to_path_buf()), &cluster.id).await;
        return Ok(before);
    };
    if engine.all_or_nothing {
        return Err(service::nothing_changed(error));
    }
    let path = root.join(relative(&cluster.id, service, name, &before)?);
    Err(service::put_back(name, &before, error, load(client, &path, target).await))
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/cluster/transfer.rs"]
mod tests;
