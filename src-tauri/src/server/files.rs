//! The files of a server, over SFTP.

use crate::audit;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::files::{ask_open_path, ask_save_path};
use crate::server::service;
use russh_sftp::client::SftpSession;
use serde::Serialize;
use tauri::{AppHandle, State};
use tokio::io::AsyncWriteExt;

/// The editor is for configuration; a bigger file is downloaded instead.
const MAX_EDIT: u64 = 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<u32>,
    pub permissions: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct Folder {
    /// Absolute, whatever was asked for.
    pub path: String,
    pub entries: Vec<FileEntry>,
}

struct Files {
    sftp: SftpSession,
    /// The SFTP channel lives as long as its connection.
    _session: crate::ssh::SshSession,
}

async fn open(pool: &DbPool, server_id: &str) -> Result<Files, String> {
    let server = service::find(pool, server_id).await?;
    let session = service::ssh_session(&server).await?;
    let sftp = session.open_sftp().await.map_err(|e| format!("No file access: {e}"))?;
    Ok(Files { sftp, _session: session })
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn failed(path: &str, error: impl std::fmt::Display) -> String {
    format!("{path}: {error}")
}

pub async fn list(sftp: &SftpSession, path: &str) -> Result<Folder, String> {
    let asked = if path.is_empty() { "." } else { path };
    let path = sftp.canonicalize(asked).await.map_err(|e| failed(asked, e))?.to_string();
    let mut entries: Vec<FileEntry> = Vec::new();
    for entry in sftp.read_dir(path.as_str()).await.map_err(|e| failed(&path, e))? {
        let name = entry.file_name().to_string();
        let full = join(&path, &name);
        let mut meta = entry.metadata();
        if entry.file_type().is_symlink() {
            // What a link points to decides whether it opens as a folder.
            if let Ok(target) = sftp.metadata(full.as_str()).await {
                meta = target;
            }
        }
        entries.push(FileEntry {
            is_dir: meta.file_type().is_dir(),
            size: meta.len(),
            modified: meta.mtime,
            permissions: meta.permissions.map(|mode| mode & 0o7777),
            path: full,
            name,
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(Folder { path, entries })
}

pub async fn read_text(sftp: &SftpSession, path: &str) -> Result<String, String> {
    let size = sftp.metadata(path).await.map_err(|e| failed(path, e))?.len();
    if size > MAX_EDIT {
        return Err("The file is larger than 1 MiB: download it instead".to_string());
    }
    let bytes = sftp.read(path).await.map_err(|e| failed(path, e))?;
    String::from_utf8(bytes).map_err(|_| "Not a text file: download it instead".to_string())
}

/// Writes in place, so the file keeps its owner and permissions.
pub async fn write(sftp: &SftpSession, path: &str, data: &[u8]) -> Result<(), String> {
    let mut file = sftp.create(path).await.map_err(|e| failed(path, e))?;
    file.write_all(data).await.map_err(|e| failed(path, e))?;
    file.close().await.map_err(|e| failed(path, e))
}

/// The path of `name` in `folder`, when it is only a name.
fn child(folder: &str, name: &str) -> Result<String, String> {
    if name.trim().is_empty() || matches!(name, "." | "..") || name.contains(['/', '\0']) {
        return Err(format!("'{name}' is not a valid name"));
    }
    Ok(join(folder, name))
}

/// Also finds a link whose target is gone.
async fn free(sftp: &SftpSession, path: &str) -> Result<(), String> {
    match sftp.symlink_metadata(path).await {
        Ok(_) => Err(format!("{} already exists here", file_name(path))),
        Err(_) => Ok(()),
    }
}

pub async fn make_folder(sftp: &SftpSession, folder: &str, name: &str) -> Result<(), String> {
    let path = child(folder, name)?;
    free(sftp, &path).await?;
    sftp.create_dir(path.as_str()).await.map_err(|e| failed(&path, e))
}

/// Gives it another name in the same folder. Never replaces something else.
pub async fn rename(sftp: &SftpSession, path: &str, name: &str) -> Result<(), String> {
    let folder = path.strip_suffix(file_name(path)).unwrap_or("/");
    let target = child(folder, name)?;
    free(sftp, &target).await?;
    sftp.rename(path, target.as_str()).await.map_err(|e| failed(path, e))
}

/// A file, a link (never what it points to) or an empty folder.
pub async fn remove(sftp: &SftpSession, path: &str) -> Result<(), String> {
    let meta = sftp.symlink_metadata(path).await.map_err(|e| failed(path, e))?;
    if !meta.file_type().is_dir() {
        return sftp.remove_file(path).await.map_err(|e| failed(path, e));
    }
    if sftp.read_dir(path).await.map_err(|e| failed(path, e))?.next().is_some() {
        return Err(format!("{} is not empty. Only an empty folder can be deleted here.", file_name(path)));
    }
    sftp.remove_dir(path).await.map_err(|e| failed(path, e))
}

#[tauri::command]
pub async fn create_folder(pool: State<'_, DbPool>, server_id: String, folder: String, name: String) -> CmdResult<()> {
    let files = open(pool.inner(), &server_id).await?;
    let result = make_folder(&files.sftp, &folder, &name).await;
    audit::record(pool.inner(), "server", &server_id, "create-folder", &join(&folder, &name), None, &result).await;
    result
}

#[tauri::command]
pub async fn rename_file(pool: State<'_, DbPool>, server_id: String, path: String, name: String) -> CmdResult<()> {
    let files = open(pool.inner(), &server_id).await?;
    let result = rename(&files.sftp, &path, &name).await;
    audit::record(pool.inner(), "server", &server_id, "rename-file", &path, Some(format!("to {name}")), &result).await;
    result
}

#[tauri::command]
pub async fn delete_file(pool: State<'_, DbPool>, server_id: String, path: String) -> CmdResult<()> {
    let files = open(pool.inner(), &server_id).await?;
    let result = remove(&files.sftp, &path).await;
    audit::record(pool.inner(), "server", &server_id, "delete-file", &path, None, &result).await;
    result
}

#[tauri::command]
pub async fn list_files(pool: State<'_, DbPool>, server_id: String, path: String) -> CmdResult<Folder> {
    list(&open(pool.inner(), &server_id).await?.sftp, &path).await
}

#[tauri::command]
pub async fn read_text_file(pool: State<'_, DbPool>, server_id: String, path: String) -> CmdResult<String> {
    read_text(&open(pool.inner(), &server_id).await?.sftp, &path).await
}

/// `original` is the text the edit started from: when the file no longer holds it, somebody else
/// changed it meanwhile and nothing is written.
#[tauri::command]
pub async fn write_text_file(
    pool: State<'_, DbPool>,
    server_id: String,
    path: String,
    original: String,
    contents: String,
) -> CmdResult<()> {
    let files = open(pool.inner(), &server_id).await?;
    if read_text(&files.sftp, &path).await? != original {
        return Err("The file changed on the server since it was opened. Open it again.".to_string());
    }
    let result = write(&files.sftp, &path, contents.as_bytes()).await;
    audit::record(pool.inner(), "server", &server_id, "edit-file", &path, None, &result).await;
    result
}

/// Returns false when the dialog was closed.
#[tauri::command]
pub async fn download_file(app: AppHandle, pool: State<'_, DbPool>, server_id: String, path: String) -> CmdResult<bool> {
    let Some(target) = ask_save_path(&app, file_name(&path)).await? else {
        return Ok(false);
    };
    let files = open(pool.inner(), &server_id).await?;
    let mut remote = files.sftp.open(path.as_str()).await.map_err(|e| failed(&path, e))?;
    // Beside the target first: a broken transfer never replaces a good file.
    let part = target.with_file_name(format!("{}.part", target.file_name().unwrap_or_default().to_string_lossy()));
    let copied = async {
        let mut local = tokio::fs::File::create(&part).await?;
        tokio::io::copy(&mut remote, &mut local).await?;
        local.flush().await?;
        tokio::fs::rename(&part, &target).await
    }
    .await;
    if let Err(e) = copied {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(failed(&path, e));
    }
    Ok(true)
}

/// Asks for a local file and puts it in `folder`. An existing file is only replaced with
/// `overwrite`. Returns its name, or `None` when the dialog was closed.
#[tauri::command]
pub async fn upload_file(
    app: AppHandle,
    pool: State<'_, DbPool>,
    server_id: String,
    folder: String,
    overwrite: bool,
) -> CmdResult<Option<String>> {
    let Some(source) = ask_open_path(&app).await? else {
        return Ok(None);
    };
    let name = source.file_name().ok_or("Not a file")?.to_string_lossy().to_string();
    let path = join(&folder, &name);
    let files = open(pool.inner(), &server_id).await?;
    if !overwrite && files.sftp.try_exists(path.as_str()).await.map_err(|e| failed(&path, e))? {
        return Err(format!("{name} already exists here. Turn on \"Replace existing\" to overwrite it."));
    }
    let result = async {
        let mut local = tokio::fs::File::open(&source).await.map_err(|e| failed(&name, e))?;
        let mut remote = files.sftp.create(path.as_str()).await.map_err(|e| failed(&path, e))?;
        tokio::io::copy(&mut local, &mut remote).await.map_err(|e| failed(&path, e))?;
        remote.close().await.map_err(|e| failed(&path, e))
    }
    .await;
    audit::record(pool.inner(), "server", &server_id, "upload-file", &path, None, &result).await;
    result.map(|_| Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_joined_once() {
        assert_eq!(join("/", "etc"), "/etc");
        assert_eq!(join("/srv/app", ".env"), "/srv/app/.env");
        assert_eq!(file_name("/srv/app/.env"), ".env");
    }

    #[test]
    fn a_new_name_stays_in_its_folder() {
        assert_eq!(child("/srv/", "a b").unwrap(), "/srv/a b");
        for bad in ["", " ", ".", "..", "a/b", "../x"] {
            assert!(child("/srv", bad).is_err(), "{bad}");
        }
    }
}
