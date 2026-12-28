use super::copies::{merge, Place};
use super::schedule::{self, ScheduleState};
use super::service::{self, Backup, Busy, Database, Reason};
use crate::audit;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::project::model::Project;
use crate::server::service::{find, ssh_session_long_lived};
use crate::ssh::SshSession;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

#[derive(Debug, Serialize)]
pub struct BackupList {
    pub databases: Vec<Database>,
    pub not_covered: Vec<String>,
    /// The backups can be listed even when the containers cannot.
    pub databases_error: Option<String>,
    pub backups: Vec<Backup>,
    /// Why the copies are not in the list.
    pub copies_error: Option<String>,
    pub schedule: Option<ScheduleState>,
}

/// A big database can be silent for minutes, so the connection keeps itself alive.
pub(super) async fn open(pool: &DbPool, project_id: &str) -> Result<(Project, SshSession), String> {
    let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(project_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?
        .ok_or("Project not found")?;
    let session = ssh_session_long_lived(&find(pool, &project.server_id).await?).await?;
    Ok((project, session))
}

#[tauri::command]
pub async fn list_backups(app: AppHandle, pool: State<'_, DbPool>, project_id: String) -> CmdResult<BackupList> {
    let (project, session) = open(pool.inner(), &project_id).await?;
    let backups = service::list(&session, &project.id).await?;
    let (found, databases_error) = match service::find(&session, &project).await {
        Ok(found) => (found, None),
        Err(e) => (Default::default(), Some(e)),
    };
    let copies = match Place::open(pool.inner(), &copies_folder(&app), &project).await {
        Ok(Some(place)) => place.list(&project.id).await,
        Ok(None) => Ok(Vec::new()),
        Err(e) => Err(e),
    };
    let (copies, copies_error) = match copies {
        Ok(copies) => (copies, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    Ok(BackupList {
        databases: found.databases,
        not_covered: found.not_covered,
        databases_error,
        backups: merge(backups, copies),
        copies_error,
        schedule: schedule::state(pool.inner(), &project.id).await?,
    })
}

pub(super) const NO_DATABASE: &str = "No database that can be backed up is running in this project";

pub(crate) fn copies_folder(app: &AppHandle) -> PathBuf {
    crate::data_dir(app).join("backups")
}

/// Brings the second place up to date, when the project has one.
pub(super) async fn copy(pool: &DbPool, local_root: &Path, session: &SshSession, project: &Project) -> Result<(), String> {
    let copied = async {
        match Place::open(pool, local_root, project).await? {
            Some(place) => place.sync(session, &project.id).await.map(|_| ()),
            None => Ok(()),
        }
    };
    copied.await.map_err(|e| format!("The backup is on the server, but it was not copied. {e}"))
}

pub(super) async fn deploying(pool: &DbPool, project_id: &str) -> Result<bool, String> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM deployments WHERE project_id = ? AND status = 'running')")
        .bind(project_id)
        .fetch_one(pool)
        .await
        .map_err(map_err)
}

/// Returns how many databases were backed up.
#[tauri::command]
pub async fn backup_now(app: AppHandle, pool: State<'_, DbPool>, project_id: String) -> CmdResult<usize> {
    let _busy = Busy::start(&project_id)?;
    let (project, session) = open(pool.inner(), &project_id).await?;
    let result = async {
        let databases = service::dump_all(&session, &project, Reason::Manual).await?.databases;
        if databases.is_empty() {
            return Err(NO_DATABASE.to_string());
        }
        copy(pool.inner(), &copies_folder(&app), &session, &project).await?;
        Ok(databases.len())
    }
    .await;
    audit::record(pool.inner(), "server", &project.server_id, "backup", &project.name, None, &result).await;
    result
}

/// Replaces what the database holds. Returns the backup that was made of it just before.
#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    pool: State<'_, DbPool>,
    project_id: String,
    service: String,
    database: String,
    file: String,
) -> CmdResult<String> {
    let _busy = Busy::start(&project_id)?;
    // After taking the lock: a deploy checks the lock after it is recorded, so one of them stops.
    if deploying(pool.inner(), &project_id).await? {
        return Err("The project is being deployed. Restore when the deploy has ended.".to_string());
    }
    let (project, session) = open(pool.inner(), &project_id).await?;
    let is_it = |b: &&Backup| b.service == service && b.database == database && b.file == file;
    let result = async {
        // One that is only left as a copy goes back to the server first.
        if !service::list(&session, &project.id).await?.iter().any(|b| is_it(&b)) {
            if let Some(place) = Place::open(pool.inner(), &copies_folder(&app), &project).await? {
                if let Some(copy) = place.list(&project.id).await?.iter().find(is_it) {
                    place.bring_back(&session, &project.id, copy).await?;
                }
            }
        }
        service::restore(&session, &project, &service, &database, &file).await
    }
    .await;
    let target = format!("{}: {service}/{database}", project.name);
    audit::record(pool.inner(), "server", &project.server_id, "restore-backup", &target, Some(file), &result).await;
    result
}

#[tauri::command]
pub async fn delete_backup(
    app: AppHandle,
    pool: State<'_, DbPool>,
    project_id: String,
    service: String,
    database: String,
    file: String,
) -> CmdResult<()> {
    let _busy = Busy::start(&project_id)?;
    let (project, session) = open(pool.inner(), &project_id).await?;
    let is_it = |b: &Backup| b.service == service && b.database == database && b.file == file;
    let result = async {
        // The copy first: a copy that is left behind would be the harder one to notice.
        if let Some(place) = Place::open(pool.inner(), &copies_folder(&app), &project).await? {
            if place.list(&project.id).await?.iter().any(is_it) {
                place.delete(&project.id, &service, &database, &file).await?;
            }
        }
        if service::list(&session, &project.id).await?.iter().any(is_it) {
            service::delete(&session, &project.id, &service, &database, &file).await?;
        }
        Ok(())
    }
    .await;
    let target = format!("{}: {service}/{database}", project.name);
    audit::record(pool.inner(), "server", &project.server_id, "delete-backup", &target, Some(file), &result).await;
    result
}

/// Shows the copies on this computer in Finder (or the system's file manager).
#[tauri::command]
pub async fn open_backup_folder(app: AppHandle) -> CmdResult<()> {
    let folder = copies_folder(&app);
    std::fs::create_dir_all(&folder).map_err(map_err)?;
    app.opener()
        .open_path(folder.to_string_lossy(), None::<&str>)
        .map_err(map_err)
}
