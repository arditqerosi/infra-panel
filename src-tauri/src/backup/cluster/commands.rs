//! What the screens call.

use super::automatic::copy;
use super::find::{Look, find};
use super::settings::{Settings, save, settings, state};
use super::transfer::{dump_all, dump_volumes, restore, VolumeBackup};
use crate::backup::commands::copies_folder;
use crate::backup::copies::{merge, Place};
use crate::backup::schedule::ScheduleState;
use crate::backup::service::{Backup, Busy, Database, Reason};
use crate::audit;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::pipeline::SharedPipelineRegistry;
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, State};

#[derive(Debug, Serialize)]
pub struct ClusterBackups {
    pub databases: Vec<Database>,
    /// The backups can be listed even when the cluster cannot be reached.
    pub databases_error: Option<String>,
    pub not_covered: Vec<String>,
    /// `on_server` = on this computer.
    pub backups: Vec<Backup>,
    pub copies_error: Option<String>,
    pub settings: Settings,
    pub state: Option<ScheduleState>,
}

#[tauri::command]
pub async fn list_cluster_backups(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<ClusterBackups> {
    let (pool, root) = (pool.inner(), copies_folder(&app));
    let settings = settings(pool, &cluster_id).await?;
    let look = async {
        let conn = clusters.get(pool, &cluster_id).await?;
        find(&conn.client, conn.cluster.namespace_list().as_deref()).await
    };
    let copies = async {
        match Place::of(pool, &root, settings.copy_to.as_deref()).await? {
            Some(place) => place.list(&cluster_id).await,
            None => Ok(Vec::new()),
        }
    };
    let (look, copies) = tokio::join!(look, copies);
    let (look, databases_error) = match look {
        Ok(look) => (look, None),
        Err(e) => (Look::default(), Some(e)),
    };
    let (copies, copies_error) = match copies {
        Ok(copies) => (copies, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    Ok(ClusterBackups {
        databases: look.targets.into_iter().map(|t| t.database).collect(),
        databases_error,
        not_covered: look.failed.into_iter().chain(look.not_covered).collect(),
        backups: merge(Place::Local(root).list(&cluster_id).await?, copies),
        copies_error,
        state: state(pool, &cluster_id).await?,
        settings,
    })
}

#[tauri::command]
pub async fn set_cluster_backup_settings(pool: State<'_, DbPool>, cluster_id: String, settings: Settings) -> CmdResult<()> {
    save(pool.inner(), &cluster_id, &settings).await
}

/// Returns how many databases were backed up.
#[tauri::command]
pub async fn backup_cluster_now(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<usize> {
    let _busy = Busy::start(&cluster_id)?;
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let root = copies_folder(&app);
    let result = async {
        let look = dump_all(&conn.client, &root, &conn.cluster, Reason::Manual, |_| true).await?;
        if look.targets.is_empty() {
            return Err("No database that can be backed up is running in this cluster".to_string());
        }
        copy(pool.inner(), &root, &cluster_id).await?;
        Ok(look.targets.len())
    }
    .await;
    audit::record(pool.inner(), "cluster", &cluster_id, "backup", &conn.cluster.name, None, &result).await;
    result
}

/// Before a server leaves the cluster. `claims`: the volumes that are only on it, `namespace/name`.
#[tauri::command]
pub async fn backup_volumes(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, claims: Vec<String>) -> CmdResult<Vec<VolumeBackup>> {
    let _busy = Busy::start(&cluster_id)?;
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let root = copies_folder(&app);
    let result = async {
        let made = dump_volumes(&conn.client, &root, &conn.cluster, &claims).await?;
        copy(pool.inner(), &root, &cluster_id).await?;
        Ok(made)
    }
    .await;
    audit::record(pool.inner(), "cluster", &cluster_id, "backup-volumes", &claims.join(", "), None, &result).await;
    result
}

/// Replaces what the database holds. Returns the backup that was made of it just before.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn restore_cluster_backup(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    service: String,
    database: String,
    file: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let _busy = Busy::start(&cluster_id)?;
    // After taking the lock: a deploy looks at the lock after it is registered, so one of them stops.
    if runs.is_running(&cluster_id).await {
        return Err("The cluster is being deployed to. Restore when the deploy has ended.".to_string());
    }
    let root = copies_folder(&app);
    let is_it = |b: &&Backup| b.service == service && b.database == database && b.file == file;
    let result = async {
        // One that is only left as a copy comes back to this computer first.
        if !Place::Local(root.clone()).list(&cluster_id).await?.iter().any(|b| is_it(&b)) {
            let settings = settings(pool.inner(), &cluster_id).await?;
            if let Some(place) = Place::of(pool.inner(), &root, settings.copy_to.as_deref()).await? {
                if let Some(copy) = place.list(&cluster_id).await?.iter().find(is_it) {
                    place.bring_here(&root, &cluster_id, copy).await?;
                }
            }
        }
        restore(&conn.client, &root, &conn.cluster, &service, &database, &file).await
    }
    .await;
    let target = format!("{service}/{database}");
    audit::record(pool.inner(), "cluster", &cluster_id, "restore-backup", &target, Some(file), &result).await;
    result
}

#[tauri::command]
pub async fn delete_cluster_backup(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, service: String, database: String, file: String) -> CmdResult<()> {
    let _busy = Busy::start(&cluster_id)?;
    let root: PathBuf = copies_folder(&app);
    let result = async {
        let settings = settings(pool.inner(), &cluster_id).await?;
        // The copy first: a copy that is left behind would be the harder one to notice.
        let second = Place::of(pool.inner(), &root, settings.copy_to.as_deref()).await?;
        for place in second.into_iter().chain([Place::Local(root.clone())]) {
            if place.list(&cluster_id).await?.iter().any(|b| b.service == service && b.database == database && b.file == file) {
                place.delete(&cluster_id, &service, &database, &file).await?;
            }
        }
        Ok(())
    }
    .await;
    let target = format!("{service}/{database}");
    audit::record(pool.inner(), "cluster", &cluster_id, "delete-backup", &target, Some(file), &result).await;
    result
}
