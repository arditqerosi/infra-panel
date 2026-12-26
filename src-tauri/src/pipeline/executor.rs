//! Where a pipeline's commands run: on the cluster's server over SSH, or on this machine for a
//! cluster that is reached with a local kubeconfig.

use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::service::expand_home;
use crate::db::DbPool;
use crate::server::model::Server;
use crate::server::service as server_service;
use crate::ssh::shell_quote;
use tokio::io::AsyncReadExt;

pub enum Executor {
    Ssh(Box<Server>),
    Local,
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
                Ok(Executor::Ssh(Box::new(server_service::find(pool, server_id).await?)))
            }
            (ACCESS_SSH_TUNNEL, None) => Err("This cluster has no server".to_string()),
            _ => Ok(Executor::Local),
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, Executor::Local)
    }

    pub fn describe(&self) -> String {
        match self {
            Executor::Ssh(server) => format!("{}@{}", server.username, server.host),
            Executor::Local => "this machine".to_string(),
        }
    }

    /// A path as the shell must see it: quoted, with a leading `~/` still meaning home.
    pub fn path(&self, path: &str) -> String {
        match (self, path.strip_prefix("~/")) {
            (Executor::Ssh(_), Some(rest)) => format!("\"$HOME\"/{}", shell_quote(rest)),
            (Executor::Ssh(_), None) if path == "~" => "\"$HOME\"".to_string(),
            (Executor::Local, _) => shell_quote(&expand_home(path).to_string_lossy()),
            _ => shell_quote(path),
        }
    }

    pub async fn run(&self, command: &str) -> Result<Output, String> {
        match self {
            Executor::Ssh(server) => {
                let conn = server_service::ssh_connect(server).await?;
                let output = conn.execute_full(command).await.map_err(|e| e.to_string())?;
                Ok(Output {
                    ok: output.status == 0,
                    stdout: output.stdout,
                    stderr: output.stderr,
                })
            }
            Executor::Local => {
                let output = local_shell(command)
                    .output()
                    .await
                    .map_err(|e| format!("Could not start a shell: {e}"))?;
                Ok(Output {
                    ok: output.status.success(),
                    stdout: String::from_utf8_lossy(&output.stdout).to_string(),
                    stderr: String::from_utf8_lossy(&output.stderr).to_string(),
                })
            }
        }
    }

    /// Runs a command to its end, handing over output as it comes. `Err` = it failed.
    pub async fn stream<F>(&self, command: &str, mut on_chunk: F) -> Result<(), String>
    where
        F: FnMut(String) + Send,
    {
        match self {
            Executor::Ssh(server) => {
                let conn = server_service::ssh_connect(server).await?;
                conn.execute_streaming(command, on_chunk)
                    .await
                    .map_err(|e| e.to_string())
            }
            Executor::Local => {
                // One stream for both outputs keeps the lines in the order they were written.
                let mut child = local_shell(&format!("{{ {command}\n}} 2>&1"))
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

fn local_shell(command: &str) -> tokio::process::Command {
    // Steps are POSIX shell scripts. On Windows they need a `sh` on the PATH (Git for Windows
    // ships one).
    let mut shell = tokio::process::Command::new("sh");
    shell.arg("-c").arg(command);
    shell.kill_on_drop(true);
    shell
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_commands_run_and_report_failure() {
        let ok = Executor::Local.run("printf hello; printf oops >&2").await.unwrap();
        assert!(ok.ok);
        assert_eq!((ok.stdout.as_str(), ok.stderr.as_str()), ("hello", "oops"));
        assert!(!Executor::Local.run("exit 3").await.unwrap().ok);
    }

    #[tokio::test]
    async fn local_streams_keep_both_outputs_and_the_exit_status() {
        let mut seen = String::new();
        let result = Executor::Local
            .stream("echo one; echo two >&2; exit 7", |chunk| seen.push_str(&chunk))
            .await;
        assert_eq!(seen, "one\ntwo\n");
        assert_eq!(result.unwrap_err(), "Command exited with status 7");
    }

    #[test]
    fn remote_paths_keep_home_expandable() {
        let ssh = Executor::Ssh(Box::new(Server {
            id: "s".into(),
            name: "s".into(),
            host: "h".into(),
            port: 22,
            username: "deploy".into(),
            auth_type: "key".into(),
            ssh_key_encrypted: None,
            password_encrypted: None,
            monitored: false,
            jump_server_id: None,
            created_at: String::new(),
        }));
        assert_eq!(ssh.path("~/platform"), "\"$HOME\"/'platform'");
        assert_eq!(ssh.path("/srv/my app"), "'/srv/my app'");
        assert_eq!(ssh.describe(), "deploy@h");
    }
}
