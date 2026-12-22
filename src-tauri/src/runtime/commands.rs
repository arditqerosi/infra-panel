use crate::audit;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::events::Emitter;
use crate::k8s::watch::SharedWatchManager;
use crate::runtime::compose::ComposeRuntime;
use crate::runtime::kube::KubeRuntime;
use crate::runtime::model::{LogTarget, MetricsSnapshot, ShellTarget, Snapshot};
use crate::runtime::shell::{SharedShellManager, ShellInput};
use crate::runtime::Runtime;
use crate::server::service as server_service;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// What a command acts on: a Kubernetes cluster or a Compose server.
#[derive(Debug, Clone, Deserialize)]
pub struct Scope {
    /// `cluster` or `server`
    pub kind: String,
    pub id: String,
}

/// Log streams that are running, by the session id the window gave them.
#[derive(Default)]
pub struct StreamRegistry {
    streams: Mutex<HashMap<String, CancellationToken>>,
}

pub type SharedStreamRegistry = Arc<StreamRegistry>;

impl StreamRegistry {
    pub async fn register(&self, session_id: &str) -> CancellationToken {
        let cancel = CancellationToken::new();
        if let Some(previous) = self
            .streams
            .lock()
            .await
            .insert(session_id.to_string(), cancel.clone())
        {
            previous.cancel();
        }
        cancel
    }

    pub async fn stop(&self, session_id: &str) {
        if let Some(cancel) = self.streams.lock().await.remove(session_id) {
            cancel.cancel();
        }
    }
}

pub async fn resolve(
    scope: &Scope,
    pool: &DbPool,
    clusters: &SharedClusterManager,
) -> Result<Box<dyn Runtime>, String> {
    match scope.kind.as_str() {
        "cluster" => {
            let conn = clusters.get(pool, &scope.id).await?;
            Ok(Box::new(KubeRuntime {
                client: conn.client.clone(),
                namespaces: conn.cluster.namespace_list(),
            }))
        }
        "server" => Ok(Box::new(ComposeRuntime {
            server: server_service::find(pool, &scope.id).await?,
        })),
        other => Err(format!("Unknown scope: {other}")),
    }
}

/// Changes are refused on a cluster marked read-only. Servers have no such switch.
pub async fn ensure_scope_writable(
    scope: &Scope,
    pool: &DbPool,
    clusters: &SharedClusterManager,
) -> Result<(), String> {
    if scope.kind == "cluster" {
        ensure_writable(&clusters.get(pool, &scope.id).await?.cluster)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn runtime_workloads(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    scope: Scope,
) -> CmdResult<Snapshot> {
    resolve(&scope, pool.inner(), clusters.inner())
        .await?
        .workloads()
        .await
}

#[tauri::command]
pub async fn runtime_metrics(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    app: AppHandle,
    scope: Scope,
) -> CmdResult<MetricsSnapshot> {
    // A watched cluster already has a recent sample.
    if scope.kind == "cluster" {
        let conn = clusters.get(pool.inner(), &scope.id).await?;
        let emitter: Emitter = Arc::new(app);
        if let Some(metrics) = watches.ensure(conn, emitter).await.metrics() {
            return Ok(metrics);
        }
    }
    resolve(&scope, pool.inner(), clusters.inner())
        .await?
        .metrics()
        .await
}

#[tauri::command]
pub async fn runtime_logs_start(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    streams: State<'_, SharedStreamRegistry>,
    scope: Scope,
    session_id: String,
    target: LogTarget,
) -> CmdResult<()> {
    let runtime = resolve(&scope, pool.inner(), clusters.inner()).await?;
    let cancel = streams.register(&session_id).await;
    let emitter: Emitter = Arc::new(app);
    let event = format!("runtime-log:{session_id}");
    tokio::spawn(async move {
        runtime.logs(target, emitter, event, cancel).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn runtime_logs_stop(
    streams: State<'_, SharedStreamRegistry>,
    session_id: String,
) -> CmdResult<()> {
    streams.stop(&session_id).await;
    Ok(())
}

#[tauri::command]
pub async fn runtime_shell_start(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    shells: State<'_, SharedShellManager>,
    scope: Scope,
    session_id: String,
    target: ShellTarget,
) -> CmdResult<()> {
    ensure_scope_writable(&scope, pool.inner(), clusters.inner()).await?;
    let runtime = resolve(&scope, pool.inner(), clusters.inner()).await?;
    let instance = target.instance.clone();
    let emitter: Emitter = Arc::new(app);
    let result = runtime.shell(target, emitter, session_id.clone()).await;
    audit::record(
        pool.inner(),
        &scope.kind,
        &scope.id,
        "shell",
        &instance,
        None,
        &result.as_ref().map(|_| ()).map_err(Clone::clone),
    )
    .await;
    shells.insert(&session_id, result?).await;
    Ok(())
}

#[tauri::command]
pub async fn shell_write(
    shells: State<'_, SharedShellManager>,
    session_id: String,
    data: Vec<u8>,
) -> CmdResult<()> {
    shells.send(&session_id, ShellInput::Data(data)).await
}

#[tauri::command]
pub async fn shell_resize(
    shells: State<'_, SharedShellManager>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> CmdResult<()> {
    shells.send(&session_id, ShellInput::Resize(cols, rows)).await
}

#[tauri::command]
pub async fn shell_close(shells: State<'_, SharedShellManager>, session_id: String) -> CmdResult<()> {
    shells.close(&session_id).await;
    Ok(())
}

#[tauri::command]
pub async fn runtime_restart(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    scope: Scope,
    workload_id: String,
) -> CmdResult<()> {
    ensure_scope_writable(&scope, pool.inner(), clusters.inner()).await?;
    let runtime = resolve(&scope, pool.inner(), clusters.inner()).await?;
    let result = runtime.restart(&workload_id).await;
    audit::record(pool.inner(), &scope.kind, &scope.id, "restart", &workload_id, None, &result).await;
    result
}

#[tauri::command]
pub async fn runtime_scale(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    scope: Scope,
    workload_id: String,
    replicas: i32,
) -> CmdResult<()> {
    ensure_scope_writable(&scope, pool.inner(), clusters.inner()).await?;
    let runtime = resolve(&scope, pool.inner(), clusters.inner()).await?;
    let result = runtime.scale(&workload_id, replicas).await;
    audit::record(
        pool.inner(),
        &scope.kind,
        &scope.id,
        "scale",
        &workload_id,
        Some(format!("replicas={replicas}")),
        &result,
    )
    .await;
    result
}
