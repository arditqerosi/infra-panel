//! The running containers of a server: state, logs, shells and actions.

use super::parse::{Container, HOST_COMMAND, PS_FORMAT, parse_host, parse_ps, parse_stats, stats_command, workloads_from};
use crate::events::{emit, Emitter};
use crate::k8s::logs::LogBatch;
use crate::runtime::model::{
    split_id, LogTarget,
    MetricsSnapshot, ShellTarget, Snapshot,
};
use crate::runtime::shell::{self, ShellHandle};
use crate::runtime::Runtime;
use crate::server::model::Server;
use crate::server::service::{ssh_connect, ssh_session_long_lived};
use crate::ssh::{shell_quote, SshConnection};
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

const SHELL: &str = "command -v bash >/dev/null 2>&1 && exec bash || exec sh";

pub struct ComposeRuntime {
    pub server: Server,
}

impl ComposeRuntime {
    async fn connect(&self) -> Result<SshConnection, String> {
        ssh_connect(&self.server).await
    }

    async fn containers(&self, conn: &SshConnection) -> Result<Vec<Container>, String> {
        let output = conn
            .execute(&format!("docker ps -a --no-trunc --format {}", shell_quote(PS_FORMAT)))
            .await
            .map_err(|e| e.to_string())?;
        Ok(parse_ps(&output))
    }
}

#[async_trait]
impl Runtime for ComposeRuntime {
    async fn workloads(&self) -> Result<Snapshot, String> {
        let conn = self.connect().await?;
        let workloads = workloads_from(&self.containers(&conn).await?);
        let mut namespaces: Vec<String> = workloads.iter().map(|w| w.namespace.clone()).collect();
        namespaces.sort();
        namespaces.dedup();
        Ok(Snapshot {
            at: chrono::Utc::now().to_rfc3339(),
            workloads,
            namespaces,
            ..Default::default()
        })
    }

    async fn logs(&self, target: LogTarget, emitter: Emitter, event: String, cancel: CancellationToken) {
        let fail = |error: String| {
            emit(&emitter, &event, &LogBatch { lines: Vec::new(), done: true, error: Some(error) });
        };
        let conn = match self.connect().await {
            Ok(conn) => conn,
            Err(e) => return fail(e),
        };
        let command = format!(
            "docker logs --tail {} {}{}",
            target.tail.unwrap_or(500),
            if target.previous { "" } else { "-f " },
            shell_quote(&target.instance)
        );
        // Output arrives in arbitrary chunks: only whole lines are sent on.
        let mut partial = String::new();
        let result = conn
            .execute_streaming_until(
                &command,
                |chunk| {
                    partial.push_str(&chunk);
                    if let Some(end) = partial.rfind('\n') {
                        let lines = partial[..end].lines().map(str::to_string).collect();
                        partial = partial[end + 1..].to_string();
                        emit(&emitter, &event, &LogBatch { lines, done: false, error: None });
                    }
                },
                cancel.clone(),
            )
            .await;
        if cancel.is_cancelled() {
            return;
        }
        emit(
            &emitter,
            &event,
            &LogBatch {
                lines: if partial.is_empty() { Vec::new() } else { vec![partial] },
                done: true,
                error: result.err().map(|e| e.to_string()),
            },
        );
    }

    async fn shell(&self, target: ShellTarget, emitter: Emitter, session_id: String) -> Result<ShellHandle, String> {
        let session = ssh_session_long_lived(&self.server).await?;
        let command = format!(
            "docker exec -it {} sh -c {}",
            shell_quote(&target.instance),
            shell_quote(SHELL)
        );
        let pty = session
            .start_pty_command(target.cols as u32, target.rows as u32, &command)
            .await
            .map_err(|e| e.to_string())?;
        Ok(shell::over_ssh(session, pty, emitter, session_id))
    }

    async fn scale(&self, workload_id: &str, replicas: i32) -> Result<(), String> {
        let (kind, project, service) = split_id(workload_id)?;
        if kind != "ComposeService" {
            return Err("Only a Compose service can be scaled".to_string());
        }
        if replicas < 0 {
            return Err("Replicas cannot be negative".to_string());
        }
        let conn = self.connect().await?;
        let containers = self.containers(&conn).await?;
        let member = containers
            .iter()
            .find(|c| c.project == project && c.service == service)
            .ok_or_else(|| format!("No container of {service} to read the Compose project from"))?;
        let files: String = member
            .config_files
            .split(',')
            .filter(|f| !f.is_empty())
            .map(|f| format!("-f {} ", shell_quote(f)))
            .collect();
        let command = format!(
            "cd {} && docker compose {files}up -d --no-recreate --scale {}={replicas} {}",
            shell_quote(&member.working_dir),
            shell_quote(service),
            shell_quote(service),
        );
        conn.execute(&command).await.map(|_| ()).map_err(|e| e.to_string())
    }

    async fn restart(&self, workload_id: &str) -> Result<(), String> {
        let conn = self.connect().await?;
        let ids: Vec<String> = self
            .containers(&conn)
            .await?
            .iter()
            .filter(|c| c.workload_id() == workload_id)
            .map(|c| shell_quote(&c.id))
            .collect();
        if ids.is_empty() {
            return Err(format!("Nothing runs as {workload_id}"));
        }
        conn.execute(&format!("docker restart {}", ids.join(" ")))
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn metrics(&self) -> Result<MetricsSnapshot, String> {
        let conn = self.connect().await?;
        let containers = self.containers(&conn).await?;
        let stats = conn
            .execute(&stats_command())
            .await
            .map_err(|e| e.to_string())?;
        let host = conn.execute(HOST_COMMAND).await.map_err(|e| e.to_string())?;
        Ok(MetricsSnapshot {
            at: chrono::Utc::now().to_rfc3339(),
            nodes: vec![parse_host(&self.server.name, &host)],
            instances: parse_stats(&stats, &containers),
            volumes: Vec::new(),
            error: None,
        })
    }
}
