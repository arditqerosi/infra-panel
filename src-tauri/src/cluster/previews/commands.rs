use super::branches::{self, Branch, News};
use super::copies::{self, Preview, StepState};
use super::make::{self, Plan, Prepared};
use super::remove::{self, Removal};
use super::setup::{self, Settings, Setup, LETS_ENCRYPT};
use super::STEPS;
use crate::audit;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::dns::driver::DnsRecord;
use crate::error::CmdResult;
use crate::k8s::watch::SharedWatchManager;
use crate::k8s::{metrics, snapshot};
use crate::pipeline::executor::Executor;
use crate::runtime::model::{MetricsSnapshot, Snapshot};
use crate::vpn::domain::dns::{self, DnsPlan};
use chrono::Utc;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::sync::Arc;
use tauri::State;

#[derive(Debug, Serialize)]
pub struct PreviewList {
    /// `None` = not set up yet.
    pub settings: Option<Settings>,
    /// Those of this row.
    pub copies: Vec<Preview>,
    /// Of every project in the cluster, for the limits that all share.
    pub all_copies: usize,
    pub all_memory: i64,
}

#[derive(Debug, Serialize)]
pub struct PreviewDetail {
    pub copy: Preview,
    pub steps: Vec<StepState>,
}

#[derive(Debug, Serialize)]
pub struct PreviewPrograms {
    pub snapshot: Snapshot,
    pub metrics: MetricsSnapshot,
}

async fn writable(pool: &DbPool, clusters: &SharedClusterManager, id: &str) -> Result<Arc<ClusterConn>, String> {
    let conn = clusters.get(pool, id).await?;
    ensure_writable(&conn.cluster)?;
    Ok(conn)
}

#[tauri::command]
pub async fn list_previews(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<PreviewList> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let settings = setup::settings(&conn.client).await?;
    let all = copies::all(&conn.client).await?;
    let (all_copies, all_memory) = (all.len(), all.iter().map(|copy| copy.memory).sum());
    let copies = all.into_iter().filter(|copy| copies::belongs(&conn.cluster, copy)).collect();
    Ok(PreviewList { settings, copies, all_copies, all_memory })
}

#[tauri::command]
pub async fn preview_setup(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Setup> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    setup::look(&conn.client).await
}

/// `token`: for Cloudflare, only with one certificate for all. It goes into the cluster, not here.
#[tauri::command]
pub async fn set_up_previews(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, settings: Settings, token: String) -> CmdResult<()> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    let result = setup::set_up(&conn.client, &settings, &token, LETS_ENCRYPT).await;
    let detail = format!("{} GB, {} copies", settings.memory, settings.copies);
    audit::record(pool.inner(), "cluster", &cluster_id, "set up previews", &settings.domain, Some(detail), &result).await;
    result
}

#[tauri::command]
pub async fn remove_preview_setup(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<()> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    if !copies::all(&conn.client).await?.is_empty() {
        return Err("Remove all copies first, also those of other projects".to_string());
    }
    let result = setup::take_back(&conn.client).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "remove preview setup", "previews", None, &result).await;
    result
}

/// Where names under `domain` lead now.
#[tauri::command]
pub async fn resolve_preview_domain(domain: String) -> CmdResult<Vec<String>> {
    setup::resolve(&domain).await
}

fn all_names(domain: &str, target: &str) -> Result<(String, Ipv4Addr), String> {
    if !super::name::is_domain(domain) {
        return Err(format!("'{domain}' is not an address such as preview.example.com"));
    }
    let target = target.trim().parse().map_err(|_| "Give the IPv4 address at which the cluster is reached")?;
    Ok((format!("*.{domain}"), target))
}

/// What the DNS record for all copies would replace, at each provider that has the domain.
#[tauri::command]
pub async fn plan_preview_dns(pool: State<'_, DbPool>, domain: String, target: String) -> CmdResult<Vec<DnsPlan>> {
    let (names, target) = all_names(&domain, &target)?;
    dns::plans(pool.inner(), &names, target).await
}

#[tauri::command]
pub async fn add_preview_dns(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    domain: String,
    target: String,
    provider_id: String,
    zone: String,
    seen: Vec<DnsRecord>,
) -> CmdResult<()> {
    writable(pool.inner(), &clusters, &cluster_id).await?;
    let (names, target) = all_names(&domain, &target)?;
    let result = async {
        let then = dns::wanted(&names, &zone, &seen, target)?;
        dns::change(pool.inner(), &names, &provider_id, &zone, &seen, &then).await.map_err(|failed| failed.why)
    }
    .await;
    audit::record(pool.inner(), "cluster", &cluster_id, "add preview DNS record", &names, Some(format!("before: {}", dns::in_words(&seen))), &result).await;
    result
}

#[tauri::command]
pub async fn list_preview_branches(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Vec<Branch>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let executor = Executor::for_cluster(pool.inner(), &conn.cluster).await?;
    branches::list(&executor, make::repo(&conn.cluster)?).await
}

/// Which copies have an older version than their branch, and whose branch is gone.
#[tauri::command]
pub async fn preview_news(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<News> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let own = copies::project_of(&conn.cluster);
    // The repository of this row knows nothing about the branches of another project.
    let copies = copies::all(&conn.client).await?.into_iter().filter(|copy| copy.project == own);
    let wanted: Vec<(String, String)> = copies.map(|copy| (copy.branch, copy.version)).collect();
    if wanted.is_empty() {
        return Ok(News::new());
    }
    let executor = Executor::for_cluster(pool.inner(), &conn.cluster).await?;
    branches::news(&executor, make::repo(&conn.cluster)?, &wanted).await
}

#[tauri::command]
pub async fn plan_preview(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, branch: String, name: String, days: Option<i64>) -> CmdResult<Plan> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    make::prepare(pool.inner(), &conn, &branch, Some(&name), days, None).await.map(|prepared| prepared.plan)
}

/// Makes the copy, then sends the files and lets go: the cluster does the rest.
async fn go(pool: &DbPool, conn: Arc<ClusterConn>, prepared: Prepared, now: Option<Preview>) -> Result<String, String> {
    let uid = make::make(&conn, &prepared, now.as_ref()).await?;
    let namespace = prepared.plan.namespace.clone();
    let pool = pool.clone();
    tauri::async_runtime::spawn(async move { make::send_files(&pool, &conn, &prepared.plan, &uid).await });
    Ok(namespace)
}

/// `version`: the one the person saw. Returns the namespace of the copy.
#[tauri::command]
pub async fn create_preview(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    branch: String,
    name: String,
    days: Option<i64>,
    version: String,
) -> CmdResult<String> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    let result = async {
        let prepared = make::prepare(pool.inner(), &conn, &branch, Some(&name), days, None).await?;
        if prepared.plan.branch.version != version {
            return Err("The branch got a newer version since you looked. Look again.".to_string());
        }
        go(pool.inner(), conn.clone(), prepared, None).await
    }
    .await;
    audit::record(pool.inner(), "cluster", &cluster_id, "create preview", &name, Some(format!("{branch} {version}")), &result).await;
    result
}

/// Brings the newest version of the branch, also after a step failed. `false` = nothing was done: the
/// copy would get the registry token for the first time, and `give_token` did not agree to it.
#[tauri::command]
pub async fn update_preview(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, give_token: bool) -> CmdResult<bool> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    let result = async {
        let (there, copy, _) = copies::find(&conn.client, &conn.cluster, &namespace).await?;
        // From a cluster's own row, the repository could be that of another project.
        if copy.project != copies::project_of(&conn.cluster) {
            return Err(format!("Open the project {} to update its copy", copy.project));
        }
        if copy.state == "removing" {
            return Err("It is being removed".to_string());
        }
        let prepared = make::prepare(pool.inner(), &conn, &copy.branch, Some(&copy.name), None, Some(&copy)).await?;
        if !give_token && make::needs_consent(&prepared, &there) {
            return Ok(false);
        }
        go(pool.inner(), conn.clone(), prepared, Some(copy)).await.map(|_| true)
    }
    .await;
    if result == Ok(false) {
        return result;
    }
    audit::record(pool.inner(), "cluster", &cluster_id, "update preview", &namespace, None, &result).await;
    result
}

#[tauri::command]
pub async fn get_preview(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String) -> CmdResult<PreviewDetail> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let (_, copy, pod) = copies::find(&conn.client, &conn.cluster, &namespace).await?;
    if !conn.cluster.read_only {
        make::remember(&conn.client, &copy).await;
    }
    Ok(PreviewDetail { copy, steps: pod.as_ref().map(copies::steps).unwrap_or_default() })
}

#[tauri::command]
pub async fn preview_step_log(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, step: String) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    copies::find(&conn.client, &conn.cluster, &namespace).await?;
    copies::log(&conn.client, &namespace, &step).await
}

/// The programs of a copy, from the same live view as the Workloads page.
#[tauri::command]
pub async fn preview_programs(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
    namespace: String,
) -> CmdResult<PreviewPrograms> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    copies::find(&conn.client, &conn.cluster, &namespace).await?;
    let inputs = watches.get(&cluster_id).await.ok_or("The live view of the cluster is not open")?.inputs();
    let only = [namespace];
    let mut snapshot = snapshot::build(&inputs, Some(&only), Vec::new());
    snapshot.workloads.retain(|workload| workload.name != STEPS);
    Ok(PreviewPrograms { snapshot, metrics: metrics::collect(&conn.client, &inputs, Some(&only)).await })
}

/// Holds the password. Everyone who has it can open the copy.
#[tauri::command]
pub async fn preview_link(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let (_, copy, _) = copies::find(&conn.client, &conn.cluster, &namespace).await?;
    let password = copies::password(&conn.client, &namespace).await?.ok_or("This copy has no password yet")?;
    Ok(format!("https://{}/#preview={password}", copy.host))
}

/// `Err` says why the address does not work (yet).
#[tauri::command]
pub async fn check_preview_address(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let (_, copy, _) = copies::find(&conn.client, &conn.cluster, &namespace).await?;
    let password = copies::password(&conn.client, &namespace).await?.ok_or("This copy has no password yet")?;
    make::answers(&copy.host, &password).await
}

#[tauri::command]
pub async fn new_preview_password(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String) -> CmdResult<()> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    let (_, copy, _) = copies::find(&conn.client, &conn.cluster, &namespace).await?;
    let result = make::new_password(&conn.client, &copy).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "new preview password", &namespace, None, &result).await;
    result
}

#[tauri::command]
pub async fn keep_preview(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, days: i64) -> CmdResult<String> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    let (_, copy, _) = copies::find(&conn.client, &conn.cluster, &namespace).await?;
    let result = make::keep(&conn.client, &copy, days, Utc::now()).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "keep preview longer", &namespace, Some(format!("{days} days")), &result).await;
    result
}

#[tauri::command]
pub async fn plan_preview_removal(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String) -> CmdResult<Removal> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    remove::plan(&conn.client, &conn.cluster, &namespace).await
}

/// `uid`: of the namespace that the person saw. Returns when it is gone, or what it still waits for.
#[tauri::command]
pub async fn remove_preview(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, uid: String) -> CmdResult<Option<String>> {
    let conn = writable(pool.inner(), &clusters, &cluster_id).await?;
    let result = remove::start(&conn.client, &conn.cluster, &namespace, &uid).await;
    audit::record(pool.inner(), "cluster", &cluster_id, "remove preview", &namespace, None, &result).await;
    result?;
    remove::wait(&conn.client, &namespace, &uid).await
}
