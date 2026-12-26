//! New versions of the app, from the releases of its repository. An update is only installed when
//! it is signed with the key whose public half is in `tauri.conf.json`.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_updater::UpdaterExt;

#[derive(Debug, Serialize)]
pub struct Update {
    pub version: String,
    pub notes: Option<String>,
}

#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// `None` = this is the newest version.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> CmdResult<Option<Update>> {
    let found = app.updater().map_err(map_err)?.check().await.map_err(map_err)?;
    Ok(found.map(|update| Update { version: update.version.clone(), notes: update.body.clone() }))
}

/// Downloads, installs and starts the new version. Not while something runs that a restart would
/// cut off.
#[tauri::command]
pub async fn install_update(app: AppHandle, pool: State<'_, DbPool>) -> CmdResult<()> {
    let update = app
        .updater()
        .map_err(map_err)?
        .check()
        .await
        .map_err(map_err)?
        .ok_or("This is already the newest version")?;
    let file = update.download(|_, _| {}, || {}).await.map_err(map_err)?;
    // After the download, which can take minutes.
    if working(pool.inner()).await? {
        return Err("A deploy, a backup or a restore is running. Update when it has ended.".to_string());
    }
    update.install(file).map_err(map_err)?;
    app.restart()
}

async fn working(pool: &DbPool) -> Result<bool, String> {
    let deploying: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM deployments WHERE status = 'running') OR EXISTS (SELECT 1 FROM pipeline_runs WHERE status = 'running')",
    )
    .fetch_one(pool)
    .await
    .map_err(map_err)?;
    Ok(deploying || crate::backup::service::any_busy())
}
