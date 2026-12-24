//! Commands that only make sense on Kubernetes. What both runtimes can do is in
//! `runtime::commands`.

use crate::audit;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::events::Emitter;
use crate::k8s::config::{CertificateInfo, ConfigMapInfo, IngressInfo, PolicyRule, SecretInfo};
use crate::k8s::watch::SharedWatchManager;
use crate::k8s::{actions, autoscale, config, yaml};
use crate::runtime::model::{split_id, MetricsSnapshot, Snapshot};
use std::sync::Arc;
use tauri::{AppHandle, State};

async fn writable(
    pool: &DbPool,
    clusters: &SharedClusterManager,
    cluster_id: &str,
) -> Result<Arc<ClusterConn>, String> {
    let conn = clusters.get(pool, cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    Ok(conn)
}

/// Starts watching a cluster (once) and returns what it holds now. Later changes arrive as
/// `workloads:<cluster id>` and `metrics:<cluster id>` events.
#[tauri::command]
pub async fn watch_cluster(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
) -> CmdResult<Snapshot> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let emitter: Emitter = Arc::new(app);
    Ok(watches.ensure(conn, emitter).await.snapshot())
}

#[tauri::command]
pub async fn cluster_metrics(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
) -> CmdResult<Option<MetricsSnapshot>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let emitter: Emitter = Arc::new(app);
    Ok(watches.ensure(conn, emitter).await.metrics())
}

#[tauri::command]
pub async fn delete_pod(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    namespace: String,
    name: String,
) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let result = actions::delete_pod(&conn.client, &namespace, &name).await;
    audit::record(
        pool.inner(),
        "cluster",
        &cluster_id,
        "delete-pod",
        &format!("{namespace}/{name}"),
        None,
        &result,
    )
    .await;
    result
}

#[tauri::command]
pub async fn rerun_job(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    workload_id: String,
) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let (kind, namespace, name) = split_id(&workload_id)?;
    let result = match kind {
        "Job" => actions::rerun_job(&conn.client, namespace, name).await,
        "CronJob" => actions::trigger_cronjob(&conn.client, namespace, name)
            .await
            .map(|_| ()),
        other => Err(format!("A {other} cannot be run again")),
    };
    audit::record(pool.inner(), "cluster", &cluster_id, "run-job", &workload_id, None, &result).await;
    result
}

/// Holds a workload at `replicas` and stops its autoscaler until `resume_autoscaler`.
#[tauri::command]
pub async fn pause_autoscaler(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    workload_id: String,
    replicas: i32,
) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let (kind, namespace, name) = split_id(&workload_id)?;
    let result = async {
        let owner = autoscale::find(&conn.client, namespace, kind, name)
            .await?
            .ok_or_else(|| format!("{name} has no autoscaler"))?;
        autoscale::pause(&conn.client, namespace, &owner, replicas).await
    }
    .await;
    audit::record(
        pool.inner(),
        "cluster",
        &cluster_id,
        "pause-autoscaler",
        &workload_id,
        Some(format!("replicas={replicas}")),
        &result,
    )
    .await;
    result
}

#[tauri::command]
pub async fn resume_autoscaler(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    workload_id: String,
) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let (kind, namespace, name) = split_id(&workload_id)?;
    let result = async {
        let owner = autoscale::find(&conn.client, namespace, kind, name)
            .await?
            .ok_or_else(|| format!("{name} has no autoscaler"))?;
        autoscale::resume(&conn.client, namespace, &owner).await
    }
    .await;
    audit::record(
        pool.inner(),
        "cluster",
        &cluster_id,
        "resume-autoscaler",
        &workload_id,
        None,
        &result,
    )
    .await;
    result
}

#[tauri::command]
pub async fn list_secrets(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Vec<SecretInfo>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    config::secrets(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[tauri::command]
pub async fn list_configmaps(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Vec<ConfigMapInfo>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    config::configmaps(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[tauri::command]
pub async fn get_configmap_value(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    namespace: String,
    name: String,
    key: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    config::configmap_value(&conn.client, &namespace, &name, &key).await
}

#[tauri::command]
pub async fn list_network_policies(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Vec<PolicyRule>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    config::network_policies(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[tauri::command]
pub async fn list_ingresses(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Vec<IngressInfo>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    config::ingresses(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[tauri::command]
pub async fn list_certificates(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Vec<CertificateInfo>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    config::certificates(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[tauri::command]
pub async fn get_workload_yaml(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    workload_id: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    yaml::read(&conn.client, &workload_id).await
}

/// With `dry_run` nothing changes: the answer is what the workload would become.
#[tauri::command]
pub async fn replace_workload_yaml(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    workload_id: String,
    yaml: String,
    dry_run: bool,
) -> CmdResult<String> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let result = yaml::replace(&conn.client, &workload_id, &yaml, dry_run).await;
    if !dry_run {
        let outcome = result.as_ref().map(|_| ()).map_err(Clone::clone);
        audit::record(pool.inner(), "cluster", &cluster_id, "edit-yaml", &workload_id, None, &outcome).await;
    }
    result
}
