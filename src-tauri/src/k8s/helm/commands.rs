use super::change::{self, Preview, Removal, Wanted};
use super::install::{self, HelmProgram};
use super::news::{self, PackageNews};
use super::password;
use super::saved::{self, Opened};
use super::source::{self, HelmSource};
use super::{details, list, HelmDetails, HelmRelease};
use crate::audit;
use crate::charts;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::files::{ask_open_path, ask_save_path};
use crate::k8s::rights::shown;
use crate::pipeline::executor::Executor;
use crate::pipeline::run::{hold_deploys, SharedPipelineRegistry};
use crate::transfer::{lock, unlock, MIN_PASSPHRASE};
use serde::Serialize;
use std::collections::BTreeMap;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn list_helm_releases(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Vec<HelmRelease>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    list(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[tauri::command]
pub async fn get_helm_release(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, name: String) -> CmdResult<HelmDetails> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    details(&conn.client, conn.cluster.namespace_list().as_deref(), &namespace, &name).await
}

/// Is the program `helm` where the commands of this cluster run?
#[tauri::command]
pub async fn helm_program(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<HelmProgram> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    install::state(&Executor::for_cluster(pool.inner(), &conn.cluster).await?).await
}

#[tauri::command]
pub async fn install_helm_program(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<HelmProgram> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let executor = Executor::for_cluster(pool.inner(), &conn.cluster).await?;
    let result = install::install(&executor).await;
    let detail = result.as_ref().ok().and_then(|program| program.version.clone());
    audit::record(pool.inner(), "cluster", &cluster_id, "helm program install", &executor.describe(), detail, &result).await;
    result
}

/// Compares what is installed with what the sources offered when they were asked last.
#[tauri::command]
pub async fn helm_news(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Vec<PackageNews>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let namespaces = conn.cluster.namespace_list();
    let releases = list(&conn.client, namespaces.as_deref()).await?;
    let sources = charts::repository::list(pool.inner()).await?;
    news::news(&conn.client, namespaces.as_deref(), &releases, &sources).await
}

#[tauri::command]
pub async fn note_helm_source(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    namespace: String,
    name: String,
    source: HelmSource,
) -> CmdResult<()> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    if !shown(conn.cluster.namespace_list().as_deref(), Some(&namespace)) {
        return Err(format!("The namespace {namespace} is not one of those shown here"));
    }
    charts::service::chart(pool.inner(), &source.source, &source.chart).await?;
    let result = source::note(&conn.client, &namespace, &name, Some(&source)).await;
    let detail = format!("{} from {}", source.chart, source.source);
    audit::record(pool.inner(), "cluster", &cluster_id, "helm source", &format!("{namespace}/{name}"), Some(detail), &result).await;
    result
}

#[derive(Debug, Serialize)]
pub struct ChartContents {
    /// All settings with their default values, and the comments of the chart's maker.
    pub defaults: String,
}

#[tauri::command]
pub async fn chart_contents(pool: State<'_, DbPool>, source: HelmSource, version: String) -> CmdResult<ChartContents> {
    let chart = charts::service::download(pool.inner(), &source.source, &source.chart, &version).await?;
    Ok(ChartContents { defaults: charts::package::read(&chart)?.defaults })
}

/// Changes nothing.
#[tauri::command]
pub async fn preview_helm_change(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, wanted: Wanted) -> CmdResult<Preview> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    change::preview(pool.inner(), &conn, &wanted).await
}

/// Changes nothing.
#[tauri::command]
pub async fn preview_helm_rollback(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, name: String, to: i64) -> CmdResult<Preview> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    change::preview_back(&conn, &namespace, &name, to).await
}

/// Changes nothing.
#[tauri::command]
pub async fn preview_helm_removal(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, name: String) -> CmdResult<Removal> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    change::preview_removal(&conn, &namespace, &name).await
}

/// A change to production asks for a name to be typed.
fn confirm(conn: &ClusterConn, name: &str, confirmed: &str) -> Result<(), String> {
    if conn.cluster.environment == "production" && confirmed != name {
        return Err(format!("Type {name} to change production"));
    }
    Ok(())
}

/// Runs a change while deploys wait, and writes it down.
async fn changing(
    pool: &DbPool,
    runs: &SharedPipelineRegistry,
    conn: &ClusterConn,
    (action, target, detail): (&str, String, String),
    work: impl std::future::Future<Output = Result<String, String>>,
) -> Result<String, String> {
    ensure_writable(&conn.cluster)?;
    let lock = hold_deploys(pool, conn, runs).await?;
    let result = work.await;
    lock.release().await;
    audit::record(pool, "cluster", &conn.cluster.id, action, &target, Some(detail), &result).await;
    result
}

/// `revision` and `digest` are those of the preview.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn change_helm_package(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    wanted: Wanted,
    why: String,
    revision: i64,
    digest: String,
    confirmed: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    confirm(&conn, &wanted.name, &confirmed)?;
    let action = if revision == 0 { "helm install" } else { "helm update" };
    let about = (action, format!("{}/{}", wanted.namespace, wanted.name), format!("{} {} from {}", wanted.source.chart, wanted.version, wanted.source.source));
    changing(pool.inner(), &runs, &conn, about, change::apply(pool.inner(), &conn, &wanted, &why, revision, &digest)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn rollback_helm_package(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    namespace: String,
    name: String,
    to: i64,
    revision: i64,
    overwrite: bool,
    confirmed: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    confirm(&conn, &name, &confirmed)?;
    let about = ("helm rollback", format!("{namespace}/{name}"), format!("from {revision} to {to}"));
    changing(pool.inner(), &runs, &conn, about, change::go_back(pool.inner(), &conn, &namespace, &name, to, revision, overwrite)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn remove_helm_package(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    namespace: String,
    name: String,
    revision: i64,
    confirmed: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let about = ("helm uninstall", format!("{namespace}/{name}"), format!("version {revision}"));
    changing(pool.inner(), &runs, &conn, about, change::remove(pool.inner(), &conn, &namespace, &name, revision, &confirmed)).await
}

/// For a chart that reads its passwords from a Secret.
#[tauri::command]
pub async fn create_password_secret(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    namespace: String,
    name: String,
    values: BTreeMap<String, String>,
) -> CmdResult<()> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    if !shown(conn.cluster.namespace_list().as_deref(), Some(&namespace)) {
        return Err(format!("The namespace {namespace} is not one of those shown here"));
    }
    let detail = values.keys().cloned().collect::<Vec<_>>().join(", ");
    let result = password::create(&conn.client, &namespace, &name, values).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "secret create", &format!("{namespace}/{name}"), Some(detail), &result).await;
    result
}

/// Without a passphrase the file can be read by everyone, so passwords stay out of it.
/// Returns false when the dialog was closed.
#[tauri::command]
pub async fn save_helm_packages(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, passphrase: Option<String>) -> CmdResult<bool> {
    if passphrase.as_ref().is_some_and(|phrase| phrase.chars().count() < MIN_PASSPHRASE) {
        return Err(format!("The file holds passwords: use at least {MIN_PASSPHRASE} characters"));
    }
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let file = saved::collect(&conn.client, conn.cluster.namespace_list().as_deref(), passphrase.is_some()).await?;
    let ending = if passphrase.is_some() { "age" } else { "json" };
    let day = chrono::Local::now().format("%Y-%m-%d");
    let Some(path) = ask_save_path(&app, &format!("packages-{day}.{ending}")).await? else { return Ok(false) };
    let bytes = match passphrase {
        Some(passphrase) => tokio::task::spawn_blocking(move || lock(&file, passphrase)).await.map_err(map_err)??,
        None => serde_json::to_vec_pretty(&file).map_err(map_err)?,
    };
    tokio::fs::write(&path, bytes).await.map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// `None` when the dialog was closed.
#[tauri::command]
pub async fn open_helm_packages(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, passphrase: String) -> CmdResult<Option<Opened>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let Some(path) = ask_open_path(&app).await? else { return Ok(None) };
    let bytes = tokio::fs::read(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
    let file = if bytes.trim_ascii_start().starts_with(b"{") {
        serde_json::from_slice(&bytes).map_err(|_| "This is not a file of packages".to_string())?
    } else if passphrase.is_empty() {
        return Err("This file is locked. Type its passphrase and open it again.".to_string());
    } else {
        tokio::task::spawn_blocking(move || unlock(&bytes, passphrase)).await.map_err(map_err)??
    };
    saved::open(pool.inner(), &conn, file).await.map(Some)
}

/// Forgets the passwords of the opened file.
#[tauri::command]
pub async fn close_helm_packages() -> CmdResult<()> {
    saved::close();
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn install_saved_package(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    file: String,
    index: usize,
    confirmed: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    // Once for the whole file, so it is the name of the cluster.
    confirm(&conn, &conn.cluster.name, &confirmed)?;
    let wanted = saved::wanted(&file, index)?;
    let about = ("helm install", format!("{}/{}", wanted.namespace, wanted.name), format!("{} {} from a file", wanted.source.chart, wanted.version));
    changing(pool.inner(), &runs, &conn, about, saved::install(pool.inner(), &conn, &wanted)).await
}
