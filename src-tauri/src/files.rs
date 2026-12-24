//! Saving something from the window to this machine. The path always comes from the system's
//! own dialog, so the window can never name a file to write by itself.

use crate::error::CmdResult;
use std::path::PathBuf;
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

/// `None` = the dialog was closed.
pub async fn ask_save_path(app: &AppHandle, suggested_name: &str) -> Result<Option<PathBuf>, String> {
    let (answer, path) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(suggested_name)
        .save_file(move |path| {
            let _ = answer.send(path);
        });
    match path.await.map_err(|e| e.to_string())? {
        Some(path) => path.into_path().map(Some).map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

/// `None` = the dialog was closed.
pub async fn ask_open_path(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let (answer, path) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_file(move |path| {
        let _ = answer.send(path);
    });
    match path.await.map_err(|e| e.to_string())? {
        Some(path) => path.into_path().map(Some).map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

/// Returns false when the dialog was closed.
#[tauri::command]
pub async fn save_text_file(app: AppHandle, suggested_name: String, contents: String) -> CmdResult<bool> {
    let Some(path) = ask_save_path(&app, &suggested_name).await? else {
        return Ok(false);
    };
    tokio::fs::write(&path, contents)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}
