//! Data actions: commands the stack's profile offers (list the database dumps, take one now,
//! show Kafka topics, Redis info). The panel runs them and shows the output; what they are is
//! the profile's business.

use crate::audit;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::snapshot::pod_status;
use crate::pipeline::executor::Executor;
use crate::profile::{self, model::DataAction};
use k8s_openapi::api::core::v1::Pod;
use kube::api::{AttachParams, ListParams};
use kube::{Api, Client};
use serde::Serialize;
use std::time::Duration;
use tauri::State;
use tokio::io::AsyncReadExt;

/// Output beyond this is cut: an action is for a look, not for a transfer.
const MAX_OUTPUT: usize = 512 * 1024;

#[derive(Debug, Serialize)]
pub struct ActionOutput {
    pub ok: bool,
    pub output: String,
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_OUTPUT {
        let mut end = MAX_OUTPUT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n… output cut");
    }
    text
}

pub async fn exec_in_pod(client: &Client, action: &DataAction) -> Result<ActionOutput, String> {
    let target = action.target.as_ref().ok_or("The action has no target")?;
    let pods = Api::<Pod>::namespaced(client.clone(), &target.namespace);
    let pod = pods
        .list(&ListParams::default().labels(&target.selector))
        .await
        .map_err(|e| e.to_string())?
        .items
        .into_iter()
        .find(|p| pod_status(p).1)
        .and_then(|p| p.metadata.name)
        .ok_or_else(|| format!("No ready pod matches {} in {}", target.selector, target.namespace))?;

    let mut params = AttachParams::default().stdin(false).stdout(true).stderr(true);
    if let Some(container) = &target.container {
        params = params.container(container);
    }
    let run = async {
        let mut process = pods
            .exec(&pod, action.command.iter().map(String::as_str), &params)
            .await
            .map_err(|e| e.to_string())?;
        let mut stdout = process.stdout().ok_or("No output stream")?;
        let mut stderr = process.stderr().ok_or("No error stream")?;
        let status = process.take_status().ok_or("No exit status")?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let _ = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        let ok = status
            .await
            .is_some_and(|status| status.status.as_deref() == Some("Success"));
        let mut output = String::from_utf8_lossy(&out).to_string();
        if !err.is_empty() {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(&String::from_utf8_lossy(&err));
        }
        Ok::<ActionOutput, String>(ActionOutput { ok, output: cut(output) })
    };
    tokio::time::timeout(Duration::from_secs(120), run)
        .await
        .map_err(|_| "The command did not finish in 2 minutes".to_string())?
}

#[tauri::command]
pub async fn run_data_action(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    action_id: String,
) -> CmdResult<ActionOutput> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let loaded = profile::load(pool.inner(), &conn.cluster, None).await?;
    let action = loaded
        .profile
        .data
        .into_iter()
        .find(|a| a.id == action_id)
        .ok_or_else(|| format!("The profile has no data action '{action_id}'"))?;
    if action.write {
        ensure_writable(&conn.cluster)?;
    }

    let result = match action.kind.as_str() {
        "exec" => exec_in_pod(&conn.client, &action).await,
        _ => {
            let executor = Executor::for_cluster(pool.inner(), &conn.cluster).await?;
            let repo = conn
                .cluster
                .repo_path
                .as_deref()
                .ok_or("This cluster has no repository path")?;
            executor
                .run_with_kubectl(&format!(
                    "cd {} && {{ {}\n}} 2>&1",
                    executor.path(repo),
                    action.run.as_deref().unwrap_or_default()
                ))
                .await
                .map(|output| ActionOutput {
                    ok: output.ok,
                    output: cut(output.stdout),
                })
        }
    };

    if action.write {
        let outcome = match &result {
            Ok(output) if output.ok => Ok(()),
            Ok(output) => Err(output.output.lines().last().unwrap_or("failed").to_string()),
            Err(error) => Err(error.clone()),
        };
        audit::record(pool.inner(), "cluster", &cluster_id, "data-action", &action.id, None, &outcome).await;
    }
    result
}
