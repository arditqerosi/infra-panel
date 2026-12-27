//! Copies of backups in a second place, so that a server that is lost does not take its backups
//! with it: in the app's folder on this computer, or on another server. Both hold the same
//! folders as the server itself, and the data passes through this app.

use super::service::{self, checked, folder, relative, Backup};
use crate::db::DbPool;
use crate::project::model::Project;
use crate::server::service::{find, ssh_session_long_lived};
use crate::ssh::{shell_quote, SshSession};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

/// `Project::backup_copy_to` for this computer; anything else is a server's id.
pub const THIS_COMPUTER: &str = "local";
/// More than the server keeps: a copy that was thinned out must not be copied again.
const KEEP_COPIES: usize = 30;
const BUFFER: usize = 256 * 1024;

pub enum Place {
    Local(PathBuf),
    Remote(SshSession),
}

fn in_shell(script: &str) -> String {
    format!("sh -c {}", shell_quote(script))
}

async fn pull<W: AsyncWrite + Unpin>(session: &SshSession, project_id: &str, backup: &Backup, output: &mut W) -> Result<(), String> {
    let path = service::backup_path(project_id, &backup.service, &backup.database, &backup.file)?;
    session
        .execute_to(&in_shell(&format!("exec cat {path}")), output)
        .await
        .map_err(|e| e.to_string())
}

/// The file only gets its name once all of it is there.
async fn push<R: AsyncRead + Unpin>(session: &SshSession, project_id: &str, backup: &Backup, input: &mut R) -> Result<(), String> {
    service::backup_path(project_id, &backup.service, &backup.database, &backup.file)?;
    let script = format!(
        "umask 077; mkdir -p {folder} && cd {folder} || exit 1
if cat > {file}.part && [ \"$(wc -c < {file}.part)\" -eq {bytes} ]; then mv {file}.part {file}; else rm -f {file}.part; echo 'The copy is not complete' >&2; exit 1; fi",
        folder = folder(project_id, &backup.service, &backup.database),
        file = backup.file,
        bytes = backup.bytes,
    );
    session.execute_from(&in_shell(&script), input).await.map_err(|e| e.to_string())
}

async fn between(source: &SshSession, target: &SshSession, project_id: &str, backup: &Backup) -> Result<(), String> {
    let (mut writer, mut reader) = tokio::io::duplex(BUFFER);
    // Owns the writer: its end is what tells the other side that the file is over.
    let read = async move { pull(source, project_id, backup, &mut writer).await };
    tokio::try_join!(read, push(target, project_id, backup, &mut reader)).map(|_| ())
}

/// The folder and the file in it are for this user only: they hold everything in the database.
pub(super) async fn private_file(path: &Path) -> std::io::Result<tokio::fs::File> {
    let mut folder = tokio::fs::DirBuilder::new();
    folder.recursive(true);
    let mut file = tokio::fs::OpenOptions::new();
    file.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        folder.mode(0o700);
        file.mode(0o600);
    }
    if let Some(parent) = path.parent() {
        folder.create(parent).await?;
    }
    file.open(path).await
}

pub(super) fn part(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.part", path.file_name().unwrap_or_default().to_string_lossy()))
}

impl Place {
    /// `None` = the project's backups are not copied.
    pub async fn open(pool: &DbPool, local_root: &Path, project: &Project) -> Result<Option<Self>, String> {
        Self::of(pool, local_root, project.backup_copy_to.as_deref()).await
    }

    pub async fn of(pool: &DbPool, local_root: &Path, copy_to: Option<&str>) -> Result<Option<Self>, String> {
        match copy_to {
            None => Ok(None),
            Some(THIS_COMPUTER) => Ok(Some(Place::Local(local_root.to_path_buf()))),
            Some(server_id) => {
                let server = find(pool, server_id).await.map_err(|_| "The server for the copies no longer exists")?;
                ssh_session_long_lived(&server)
                    .await
                    .map(|session| Some(Place::Remote(session)))
                    .map_err(|e| format!("{}: {e}", server.name))
            }
        }
    }

    pub async fn list(&self, project_id: &str) -> Result<Vec<Backup>, String> {
        match self {
            Place::Remote(session) => service::list(session, project_id).await,
            Place::Local(root) => {
                let root = root.join(checked("project", project_id)?);
                tokio::task::spawn_blocking(move || service::parse_list(&local_files(&root)))
                    .await
                    .map_err(|e| e.to_string())
            }
        }
    }

    async fn put(&self, source: &SshSession, project_id: &str, backup: &Backup) -> Result<(), String> {
        match self {
            Place::Remote(target) => between(source, target, project_id, backup).await,
            Place::Local(root) => {
                let path = root.join(relative(project_id, &backup.service, &backup.database, &backup.file)?);
                let part = part(&path);
                let copied = async {
                    let mut file = private_file(&part).await.map_err(|e| e.to_string())?;
                    pull(source, project_id, backup, &mut file).await?;
                    file.flush().await.map_err(|e| e.to_string())?;
                    file.sync_all().await.map_err(|e| e.to_string())?;
                    if file.metadata().await.map_err(|e| e.to_string())?.len() != backup.bytes {
                        return Err("The copy is not complete".to_string());
                    }
                    tokio::fs::rename(&part, &path).await.map_err(|e| e.to_string())
                }
                .await;
                if copied.is_err() {
                    let _ = tokio::fs::remove_file(&part).await;
                }
                copied
            }
        }
    }

    /// Puts a copy back on the project's server.
    pub async fn bring_back(&self, target: &SshSession, project_id: &str, backup: &Backup) -> Result<(), String> {
        match self {
            Place::Remote(source) => between(source, target, project_id, backup).await,
            Place::Local(root) => {
                let path = root.join(relative(project_id, &backup.service, &backup.database, &backup.file)?);
                let mut file = tokio::fs::File::open(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
                push(target, project_id, backup, &mut file).await
            }
        }
    }

    pub async fn delete(&self, project_id: &str, service: &str, database: &str, file: &str) -> Result<(), String> {
        match self {
            Place::Remote(session) => service::delete(session, project_id, service, database, file).await,
            Place::Local(root) => {
                let path = root.join(relative(project_id, service, database, file)?);
                tokio::fs::remove_file(&path).await.map_err(|e| format!("{}: {e}", path.display()))
            }
        }
    }

    /// Copies what is missing here. Backups made before a deploy or a restore are only meant for
    /// going back a step, and stay on the server. Returns how many were copied.
    pub async fn sync(&self, source: &SshSession, project_id: &str) -> Result<usize, String> {
        let copies = self.list(project_id).await?;
        let missing: Vec<Backup> = service::list(source, project_id)
            .await?
            .into_iter()
            .filter(|b| to_copy(b, &copies))
            .collect();
        for backup in &missing {
            self.put(source, project_id, backup)
                .await
                .map_err(|e| format!("{} ({}): {e}", backup.database, backup.service))?;
        }
        self.thin_out(project_id).await;
        Ok(missing.len())
    }

    /// The same for backups that are made on this computer, as those of a cluster are.
    pub(super) async fn sync_from_here(&self, root: &Path, id: &str) -> Result<(), String> {
        let Place::Remote(target) = self else { return Ok(()) };
        let (here, copies) = (Place::Local(root.to_path_buf()), self.list(id).await?);
        for backup in here.list(id).await?.iter().filter(|b| to_copy(b, &copies)) {
            here.bring_back(target, id, backup).await.map_err(|e| format!("{} ({}): {e}", backup.database, backup.service))?;
        }
        self.thin_out(id).await;
        Ok(())
    }

    pub(super) async fn bring_here(&self, root: &Path, id: &str, backup: &Backup) -> Result<(), String> {
        match self {
            Place::Remote(source) => Place::Local(root.to_path_buf()).put(source, id, backup).await,
            Place::Local(_) => Ok(()),
        }
    }

    pub(super) async fn thin_out(&self, id: &str) {
        for old in too_many(&self.list(id).await.unwrap_or_default(), "schedule", KEEP_COPIES) {
            // Too many old copies are no reason to fail.
            let _ = self.delete(id, &old.service, &old.database, &old.file).await;
        }
    }
}

fn to_copy(backup: &Backup, copies: &[Backup]) -> bool {
    matches!(backup.reason.as_str(), "manual" | "schedule") && !copies.iter().any(|copy| copy.same_as(backup))
}

/// Those of one reason beyond the newest of each database. `copies` is newest first.
pub(super) fn too_many<'a>(copies: &'a [Backup], reason: &str, keep: usize) -> Vec<&'a Backup> {
    let mut seen: std::collections::HashMap<(&str, &str), usize> = Default::default();
    copies
        .iter()
        .filter(|b| b.reason == reason)
        .filter(|b| {
            let count = seen.entry((&b.service, &b.database)).or_default();
            *count += 1;
            *count > keep
        })
        .collect()
}

/// In the form a server lists them: the root, then `size ./service/database/file`.
fn local_files(root: &Path) -> String {
    let folders = |path: &Path| -> Vec<std::fs::DirEntry> {
        std::fs::read_dir(path).map(|entries| entries.flatten().collect()).unwrap_or_default()
    };
    let mut text = format!("{}\n", root.display());
    for service in folders(root) {
        for database in folders(&service.path()) {
            for file in folders(&database.path()) {
                let Ok(meta) = file.metadata() else { continue };
                if meta.is_file() {
                    text.push_str(&format!(
                        "{} ./{}/{}/{}\n",
                        meta.len(),
                        service.file_name().to_string_lossy(),
                        database.file_name().to_string_lossy(),
                        file.file_name().to_string_lossy()
                    ));
                }
            }
        }
    }
    text
}

/// One list of what is on the server and what is only a copy, newest first.
pub fn merge(on_server: Vec<Backup>, copies: Vec<Backup>) -> Vec<Backup> {
    let mut all = on_server;
    for copy in copies {
        match all.iter_mut().find(|b| b.same_as(&copy)) {
            Some(backup) => backup.copied = true,
            None => all.push(Backup { on_server: false, copied: true, ..copy }),
        }
    }
    service::sort(&mut all);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(files: &[&str]) -> Vec<Backup> {
        let lines: String = files.iter().map(|f| format!("5 ./db/shop/{f}\n")).collect();
        service::parse_list(&format!("/x\n{lines}"))
    }

    #[test]
    fn a_copy_and_its_backup_are_one_row() {
        let (a, b, c) = ("20261226T030000000Z-schedule.dump", "20261225T030000000Z-schedule.dump", "20261224T030000000Z-manual.dump");
        let all = merge(listed(&[a, b]), listed(&[b, c]));
        let rows: Vec<_> = all.iter().map(|r| (r.file.as_str(), r.on_server, r.copied)).collect();
        assert_eq!(rows, vec![(a, true, false), (b, true, true), (c, false, true)]);
    }

    #[test]
    fn only_old_scheduled_copies_are_thinned_out() {
        let mut files: Vec<String> = (1..=31).map(|day| format!("202612{day:02}T030000000Z-schedule.dump")).collect();
        files.extend((1..=31).map(|day| format!("202611{:02}T030000000Z-manual.dump", day.min(30))));
        let copies = listed(&files.iter().map(String::as_str).collect::<Vec<_>>());
        let old: Vec<_> = too_many(&copies, "schedule", KEEP_COPIES).iter().map(|b| b.file.clone()).collect();
        assert_eq!(old, vec!["20261201T030000000Z-schedule.dump"]);
    }

    #[test]
    fn local_copies_are_found_and_half_made_ones_are_not() {
        let root = std::env::temp_dir().join(format!("copies-{}", uuid::Uuid::new_v4()));
        let folder = root.join("db/shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("20261226T030000000Z-schedule.dump"), "12345").unwrap();
        std::fs::write(folder.join("20261227T030000000Z-schedule.dump.part"), "1").unwrap();
        let found = service::parse_list(&local_files(&root));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].service.as_str(), found[0].bytes), ("db", 5));
        std::fs::remove_dir_all(root).unwrap();
    }
}
