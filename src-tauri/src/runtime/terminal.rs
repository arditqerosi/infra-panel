//! A terminal in a cluster's repository: where `make`, `kubectl` and prompts are at home. It
//! opens where the deploy steps run, on this machine or on the cluster's server.

use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::repository;
use crate::cluster::service::{default_kubeconfig_path, ensure_writable, expand_home};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::events::Emitter;
use crate::pipeline::executor::Executor;
use crate::runtime::shell::{self, SharedShellManager, ShellHandle, ShellInput};
use crate::server::service::ssh_session_long_lived;
use crate::ssh::shell_quote;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn pty_size(cols: u16, rows: u16) -> PtySize {
    PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }
}

/// A kubeconfig that only names the context. kubectl takes `current-context` from the first file
/// in `KUBECONFIG`, so the terminal talks to this cluster and the user's own file is not changed.
fn write_context_overlay(session_id: &str, context: &str) -> Result<PathBuf, String> {
    let path = std::env::temp_dir().join(format!("infra-panel-{session_id}.yaml"));
    let text = format!(
        "apiVersion: v1\nkind: Config\ncurrent-context: {}\n",
        serde_json::Value::from(context)
    );
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// The user's login shell in `dir`. `remove_after` is deleted when the shell ends.
pub fn start_local(
    dir: &Path,
    env: &[(String, String)],
    remove_after: Option<PathBuf>,
    cols: u16,
    rows: u16,
    emitter: Emitter,
    session_id: String,
) -> Result<ShellHandle, String> {
    let pair = native_pty_system()
        .openpty(pty_size(cols, rows))
        .map_err(|e| format!("Could not open a terminal: {e}"))?;
    let mut command = CommandBuilder::new_default_prog();
    command.cwd(dir);
    command.env("TERM", "xterm-256color");
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("Could not start a shell: {e}"))?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let master = pair.master;
    let mut killer = child.clone_killer();

    let cancel = CancellationToken::new();
    let exited = CancellationToken::new();
    let (input, mut inputs) = mpsc::channel::<ShellInput>(64);

    // Reading and writing a local terminal blocks, so each side has its own thread.
    let (reader_cancel, reader_exited) = (cancel.clone(), exited.clone());
    std::thread::spawn(move || {
        let output_event = format!("pty-output-{session_id}");
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            emitter.emit_json(&output_event, serde_json::json!(&buf[..n]));
        }
        let _ = child.wait();
        reader_exited.cancel();
        if let Some(path) = remove_after {
            let _ = std::fs::remove_file(path);
        }
        emitter.emit_json(&format!("pty-exit-{session_id}"), serde_json::Value::Null);
        reader_cancel.cancel();
    });
    std::thread::spawn(move || {
        while let Some(input) = inputs.blocking_recv() {
            let sent = match input {
                ShellInput::Data(data) => writer.write_all(&data).and_then(|_| writer.flush()).is_ok(),
                ShellInput::Resize(cols, rows) => master.resize(pty_size(cols, rows)).is_ok(),
            };
            if !sent {
                break;
            }
        }
    });
    let killer_cancel = cancel.clone();
    tokio::spawn(async move {
        tokio::select! {
            biased;
            // Already gone: its process id may belong to another program by now.
            _ = exited.cancelled() => {}
            _ = killer_cancel.cancelled() => { let _ = killer.kill(); }
        }
    });

    Ok(ShellHandle { input, cancel })
}

fn local_environment(cluster: &Cluster, session_id: &str) -> Result<(Vec<(String, String)>, Option<PathBuf>), String> {
    let base = match cluster.kubeconfig_path.as_deref().filter(|p| !p.is_empty()) {
        Some(path) => expand_home(path),
        None => default_kubeconfig_path(),
    };
    let overlay = match cluster.context.as_deref().filter(|c| !c.is_empty()) {
        Some(context) => Some(write_context_overlay(session_id, context)?),
        None => None,
    };
    let files = std::env::join_paths(overlay.iter().chain(std::iter::once(&base))).map_err(|e| e.to_string())?;
    Ok((
        vec![("KUBECONFIG".to_string(), files.to_string_lossy().to_string())],
        overlay,
    ))
}

fn remote_command(directory: Option<String>, kubeconfig: Option<&str>) -> String {
    let mut command = String::new();
    if let Some(path) = kubeconfig.filter(|p| !p.is_empty()) {
        let path = shell_quote(path);
        command.push_str(&format!("[ -r {path} ] && export KUBECONFIG={path}; "));
    }
    if let Some(directory) = directory {
        command.push_str(&format!("cd {directory} && "));
    }
    command.push_str("exec \"${SHELL:-sh}\" -l");
    command
}

pub async fn start(
    pool: &DbPool,
    cluster: &Cluster,
    cols: u16,
    rows: u16,
    emitter: Emitter,
    session_id: String,
) -> Result<ShellHandle, String> {
    ensure_writable(cluster)?;
    let executor = Executor::for_cluster(pool, cluster).await?;
    let repo = cluster.repo_path.as_deref().filter(|p| !p.is_empty());
    match &executor {
        Executor::Ssh(server) => {
            let command = remote_command(
                repo.map(|repo| executor.path(repo)),
                cluster.remote_kubeconfig_path.as_deref(),
            );
            let session = ssh_session_long_lived(server).await?;
            let pty = session
                .start_pty_command(cols as u32, rows as u32, &command)
                .await
                .map_err(|e| e.to_string())?;
            Ok(shell::over_ssh(session, pty, emitter, session_id))
        }
        Executor::Local => {
            let dir = match repo {
                Some(repo) => expand_home(repo),
                None => dirs::home_dir().ok_or("No home folder")?,
            };
            if !dir.is_dir() {
                return Err(format!("{} is not a folder", dir.display()));
            }
            let (env, overlay) = local_environment(cluster, &session_id)?;
            start_local(&dir, &env, overlay, cols, rows, emitter, session_id)
        }
    }
}

#[tauri::command]
pub async fn cluster_terminal_start(
    app: AppHandle,
    pool: State<'_, DbPool>,
    shells: State<'_, SharedShellManager>,
    cluster_id: String,
    session_id: String,
    cols: u16,
    rows: u16,
) -> CmdResult<()> {
    let cluster = repository::find(pool.inner(), &cluster_id).await?;
    let emitter: Emitter = Arc::new(app);
    let result = start(pool.inner(), &cluster, cols, rows, emitter, session_id.clone()).await;
    let outcome = result.as_ref().map(|_| ()).map_err(Clone::clone);
    audit::record(pool.inner(), "cluster", &cluster_id, "terminal", &cluster.name, None, &outcome).await;
    shells.insert(&session_id, result?).await;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/runtime/terminal.rs"]
mod tests;
