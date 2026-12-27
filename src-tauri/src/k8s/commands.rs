//! Commands that only make sense on Kubernetes. What both runtimes can do is in
//! `runtime::commands`.

use crate::audit;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::events::Emitter;
use crate::k8s::config::{CertificateInfo, ConfigMapInfo, IngressInfo, PolicyRule, SecretInfo};
use crate::k8s::revisions::{self, Revision};
use crate::k8s::watch::SharedWatchManager;
use crate::k8s::volumes::{self, Volumes};
use crate::pipeline::commands::{ensure_no_deploy, registry_credentials, SharedPipelineRegistry};
use crate::pipeline::registry::parse_image;
use crate::runtime::SharedStreamRegistry;
use crate::server::images::{self, ImageScan, WantedImage};
use crate::server::logs::LogHits;
use crate::server::security::Finding;
use crate::server::service as server_service;
use crate::k8s::{actions, autoscale, config, log_search, nodes, security, yaml};
use crate::runtime::model::{split_id, MetricsSnapshot, Snapshot};
use std::sync::Arc;
use std::collections::BTreeSet;
use tauri::{AppHandle, Emitter as _, State};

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

#[tauri::command]
pub async fn suspend_cronjob(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, workload_id: String, suspend: bool) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let (kind, namespace, name) = split_id(&workload_id)?;
    if kind != "CronJob" {
        return Err(format!("A {kind} has no schedule"));
    }
    let result = actions::suspend_cronjob(&conn.client, namespace, name, suspend).await;
    let action = if suspend { "pause-cronjob" } else { "resume-cronjob" };
    audit::record(pool.inner(), "cluster", &cluster_id, action, &workload_id, None, &result).await;
    result
}

#[tauri::command]
pub async fn list_revisions(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, workload_id: String) -> CmdResult<Vec<Revision>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let (_, namespace, name) = split_id(&workload_id)?;
    revisions::list(&conn.client, namespace, name).await
}

#[tauri::command]
pub async fn go_back_to_revision(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    workload_id: String,
    number: i64,
) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let (kind, namespace, name) = split_id(&workload_id)?;
    if kind != "Deployment" {
        return Err(format!("A {kind} has no earlier versions to go back to"));
    }
    ensure_no_deploy(pool.inner(), &conn, runs.inner()).await?;
    let result = revisions::go_back(&conn.client, namespace, name, number).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "go-back", &workload_id, Some(format!("version={number}")), &result).await;
    result
}

/// In one namespace, or in all that the cluster is limited to.
#[tauri::command]
pub async fn search_cluster_logs(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
    text: String,
    minutes: i64,
    namespace: Option<String>,
) -> CmdResult<LogHits> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let watch = watches.ensure(conn.clone(), Arc::new(app)).await;
    let only = namespace.map(|name| vec![name]).or_else(|| conn.cluster.namespace_list());
    log_search::search(&conn.client, &watch.inputs().pods, only.as_deref(), &text, minutes).await
}

#[tauri::command]
pub async fn cordon_node(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String, closed: bool) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let result = nodes::cordon(&conn.client, &node, closed).await;
    let action = if closed { "cordon-node" } else { "uncordon-node" };
    audit::record(pool.inner(), "cluster", &cluster_id, action, &node, None, &result).await;
    result
}

#[tauri::command]
pub async fn plan_drain(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String) -> CmdResult<nodes::DrainPlan> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    nodes::plan(&conn.client_once, &node).await
}

/// The pod it is at arrives as `drain-<session_id>`; `logs_stop` stops it.
#[tauri::command]
pub async fn drain_node(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    streams: State<'_, SharedStreamRegistry>,
    cluster_id: String,
    node: String,
    session_id: String,
) -> CmdResult<()> {
    let conn = writable(pool.inner(), clusters.inner(), &cluster_id).await?;
    let cancel = streams.register(&session_id).await;
    let event = format!("drain-{session_id}");
    let result = nodes::drain(&conn.client_once, &node, &cancel, |text| {
        let _ = app.emit(&event, text);
    })
    .await;
    streams.stop(&session_id).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "drain-node", &node, None, &result).await;
    result
}

/// Waiting system updates of a node that is one of the saved servers. `None` = it is not.
#[tauri::command]
pub async fn node_updates(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, watches: State<'_, SharedWatchManager>, cluster_id: String, node: String) -> CmdResult<Option<NodeUpdates>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let inputs = watches.ensure(conn, Arc::new(app)).await.inputs();
    let addresses: Vec<String> = inputs
        .nodes
        .iter()
        .filter(|n| n.metadata.name.as_ref() == Some(&node))
        .flat_map(|n| n.status.iter().flat_map(|s| s.addresses.iter().flatten()))
        .map(|address| address.address.clone())
        .collect();
    let servers = sqlx::query_as::<_, crate::server::model::Server>("SELECT * FROM servers ORDER BY name").fetch_all(pool.inner()).await.map_err(map_err)?;
    let Some(server) = servers.into_iter().find(|server| addresses.contains(&server.host)) else { return Ok(None) };
    let findings = crate::server::security::check(&server_service::ssh_session_long_lived(&server).await?, &server).await?;
    let detail = findings.into_iter().find(|f| f.title == crate::server::security::UPDATES).map(|f| f.detail);
    Ok(Some(NodeUpdates { server: server.name, detail: detail.unwrap_or_default() }))
}

#[derive(Debug, serde::Serialize)]
pub struct NodeUpdates {
    pub server: String,
    pub detail: String,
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
pub async fn list_volumes(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
) -> CmdResult<Volumes> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let emitter: Emitter = Arc::new(app);
    let watch = watches.ensure(conn.clone(), emitter).await;
    let usage = watch.metrics().map(|m| m.volumes).unwrap_or_default();
    let mut volumes =
        volumes::list(&conn.client, conn.cluster.namespace_list().as_deref(), &watch.inputs(), &usage).await?;
    volumes::forecast(pool.inner(), &cluster_id, &mut volumes.claims).await?;
    Ok(volumes)
}

#[tauri::command]
pub async fn cluster_security(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
) -> CmdResult<Vec<Finding>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let emitter: Emitter = Arc::new(app);
    let watch = watches.ensure(conn.clone(), emitter).await;
    security::check(&conn.client, conn.cluster.namespace_list().as_deref(), &watch.inputs()).await
}

/// The registry of the saved login and the images that are in it. The login is only known to
/// belong to the images that the profile names.
async fn login_of(pool: &DbPool, conn: &ClusterConn) -> Option<(String, String, String)> {
    let (user, token) = registry_credentials(&conn.cluster.id)?;
    let profile = crate::profile::load(pool, &conn.cluster, None).await.ok()?.profile;
    let hosts: BTreeSet<String> = profile.versions?.images.iter().map(|image| parse_image(image).host).collect();
    // With two registries it is not known which one the login is for.
    let mut hosts = hosts.into_iter();
    let host = hosts.next().filter(|_| hosts.next().is_none())?;
    Some((host, user, token))
}

/// Scans the images that run in the cluster, with Docker on a server. Which image is scanned
/// arrives as `scan-<session_id>`. `runtime_logs_stop` stops it.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn scan_cluster_images(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    streams: State<'_, SharedStreamRegistry>,
    cluster_id: String,
    server_id: String,
    session_id: String,
) -> CmdResult<Vec<ImageScan>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let emitter: Emitter = Arc::new(app.clone());
    let inputs = watches.ensure(conn.clone(), emitter).await.inputs();
    let running = security::running_images(&inputs, conn.cluster.namespace_list().as_deref());
    let login = login_of(pool.inner(), &conn).await;
    let host = |image: &str| match parse_image(image).host {
        host if host == "docker.io" => "registry-1.docker.io".to_string(),
        host => host,
    };
    let wanted = running
        .into_iter()
        .map(|image| WantedImage {
            saved_login: login.as_ref().is_some_and(|(registry, ..)| *registry == host(&image.pull)),
            pull: image.pull,
            name: image.name,
        })
        .collect();
    // Docker Hub has a name of its own in Docker's settings.
    let login = login.map(|(registry, user, token)| match registry.as_str() {
        "registry-1.docker.io" => ("https://index.docker.io/v1/".to_string(), user, token),
        _ => (registry, user, token),
    });
    let server = server_service::find(pool.inner(), &server_id).await?;
    let cancel = streams.register(&session_id).await;
    let event = format!("scan-{session_id}");
    let result = async {
        let session = server_service::ssh_session_long_lived(&server).await?;
        images::scan_list(&session, wanted, login, cancel, |text| {
            let _ = app.emit(&event, text);
        })
        .await
    }
    .await;
    streams.stop(&session_id).await;
    let outcome = result.as_ref().map(|_| ()).map_err(Clone::clone);
    audit::record(pool.inner(), "cluster", &cluster_id, "scan-images", &server.name, None, &outcome).await;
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
