//! Where a pipeline's commands run: on the cluster's server over SSH, or on this machine for a
//! cluster that is reached with a local kubeconfig.

use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::remote_kubectl::RemoteKubectl;
use crate::cluster::service::{expand_home, kubectl_files};
use crate::db::DbPool;
use crate::server::model::Server;
use crate::server::service as server_service;
use crate::ssh::shell_quote;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

pub enum Executor {
    Ssh(Box<Server>, RemoteKubectl),
    Local(LocalKubectl),
}

/// Points `kubectl` in local commands at the cluster, whatever the user's current context is.
#[derive(Default)]
pub struct LocalKubectl {
    kubeconfig: Option<String>,
    overlay: Option<PathBuf>,
}

impl LocalKubectl {
    fn for_cluster(cluster: &Cluster) -> Result<Self, String> {
        let (files, overlay) = kubectl_files(cluster, &Uuid::new_v4().to_string())?;
        Ok(Self { kubeconfig: Some(files), overlay })
    }
}

impl Drop for LocalKubectl {
    fn drop(&mut self) {
        if let Some(path) = &self.overlay {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Executor {
    pub async fn for_cluster(pool: &DbPool, cluster: &Cluster) -> Result<Self, String> {
        match (cluster.access_kind.as_str(), cluster.server_id.as_deref()) {
            (ACCESS_SSH_TUNNEL, Some(server_id)) => {
                Ok(Executor::Ssh(Box::new(server_service::find(pool, server_id).await?), RemoteKubectl::of(cluster)))
            }
            (ACCESS_SSH_TUNNEL, None) => Err("This cluster has no server".to_string()),
            _ => Ok(Executor::Local(LocalKubectl::for_cluster(cluster)?)),
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, Executor::Local(_))
    }

    pub fn describe(&self) -> String {
        match self {
            Executor::Ssh(server, _) => format!("{}@{}", server.username, server.host),
            Executor::Local(_) => "this machine".to_string(),
        }
    }

    /// A path as the shell must see it: quoted, with a leading `~/` still meaning home.
    pub fn path(&self, path: &str) -> String {
        match (self, path.strip_prefix("~/")) {
            (Executor::Ssh(..), Some(rest)) => format!("\"$HOME\"/{}", shell_quote(rest)),
            (Executor::Ssh(..), None) if path == "~" => "\"$HOME\"".to_string(),
            (Executor::Local(_), _) => shell_quote(&expand_home(path).to_string_lossy()),
            _ => shell_quote(path),
        }
    }

    /// The app's own commands, such as `git`. On a server they get no kubeconfig.
    pub async fn run(&self, command: &str) -> Result<Output, String> {
        self.output(command, &[]).await
    }

    /// Like `run`, for a command of the stack: `kubectl` in it talks to this cluster.
    pub async fn run_with_kubectl(&self, command: &str) -> Result<Output, String> {
        match self {
            Executor::Ssh(_, kubectl) => {
                let lent = kubectl.wrap(command)?;
                self.output(&lent.command, &lent.input).await
            }
            Executor::Local(_) => self.run(command).await,
        }
    }

    /// With `input` as its standard input. Here `kubectl` talks to this cluster on this machine only.
    pub async fn run_with_input(&self, command: &str, input: &[u8]) -> Result<Output, String> {
        self.output(command, input).await
    }

    async fn output(&self, command: &str, input: &[u8]) -> Result<Output, String> {
        match self {
            Executor::Ssh(server, _) => {
                let conn = server_service::ssh_connect(server).await?;
                let output = conn.execute_with_input(command, input).await.map_err(|e| e.to_string())?;
                Ok(Output {
                    ok: output.status == 0,
                    stdout: output.stdout,
                    stderr: output.stderr,
                })
            }
            Executor::Local(kubectl) => {
                let mut child = local_shell(command, kubectl)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("Could not start a shell: {e}"))?;
                let mut stdin = child.stdin.take().ok_or("No input to the shell")?;
                // At the same time: a command that answers before it read everything would wait for
                // us, and we for it. One that does not read its input ends it early, which is fine.
                let write = async move {
                    let _ = stdin.write_all(input).await;
                    drop(stdin);
                };
                let ((), output) = tokio::join!(write, child.wait_with_output());
                let output = output.map_err(|e| e.to_string())?;
                Ok(Output {
                    ok: output.status.success(),
                    stdout: String::from_utf8_lossy(&output.stdout).to_string(),
                    stderr: String::from_utf8_lossy(&output.stderr).to_string(),
                })
            }
        }
    }

    /// Runs a step to its end, handing over output as it comes. `kubectl` in it talks to this
    /// cluster. `Err` = it failed.
    pub async fn stream<F>(&self, command: &str, mut on_chunk: F) -> Result<(), String>
    where
        F: FnMut(String) + Send,
    {
        match self {
            Executor::Ssh(server, kubectl) => {
                let lent = kubectl.wrap(command)?;
                let conn = server_service::ssh_connect(server).await?;
                conn.execute_streaming(&lent.command, &lent.input, on_chunk)
                    .await
                    .map_err(|e| e.to_string())
            }
            Executor::Local(kubectl) => {
                // One stream for both outputs keeps the lines in the order they were written.
                let mut child = local_shell(&format!("{{ {command}\n}} 2>&1"), kubectl)
                    .stdout(std::process::Stdio::piped())
                    .stdin(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("Could not start a shell: {e}"))?;
                let mut stdout = child.stdout.take().ok_or("No output from the shell")?;
                let mut buf = [0u8; 8192];
                loop {
                    match stdout.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => on_chunk(String::from_utf8_lossy(&buf[..n]).to_string()),
                    }
                }
                let status = child.wait().await.map_err(|e| e.to_string())?;
                if status.success() {
                    Ok(())
                } else {
                    Err(match status.code() {
                        Some(code) => format!("Command exited with status {code}"),
                        None => "Command was stopped by a signal".to_string(),
                    })
                }
            }
        }
    }
}

fn local_shell(command: &str, kubectl: &LocalKubectl) -> tokio::process::Command {
    // Steps are POSIX shell scripts. On Windows they need a `sh` on the PATH (Git for Windows
    // ships one).
    let mut shell = tokio::process::Command::new("sh");
    shell.arg("-c").arg(command);
    shell.kill_on_drop(true);
    if let Some(files) = &kubectl.kubeconfig {
        shell.env("KUBECONFIG", files);
    }
    shell
}

#[cfg(test)]
#[path = "../../tests/unit/pipeline/executor.rs"]
mod tests;
