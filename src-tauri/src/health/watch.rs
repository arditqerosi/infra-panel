//! Watches the clusters whose switch "Watch" is on, from the start of the app: does the cluster
//! answer, is a workload or a node in trouble, does an alert fire.

use super::{problems, Tracker};
use crate::events::Emitter;
use crate::k8s::{history, logs, volumes};
use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::{access, repository};
use crate::cluster::service::{kubeconfig_account, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::k8s::watch::SharedWatchManager;
use crate::limits::{self, Limits, Owner};
use crate::runtime::model::{MetricsSnapshot, Snapshot};
use crate::server::monitor::{usage_problems, FINE_AGAIN};
use crate::server::service as server_service;
use crate::tunnel::is_refusal;
use crate::{monitoring, notify, secrets, tray};
use futures::StreamExt;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use tokio::sync::{Mutex, Notify};

const EVERY: Duration = Duration::from_secs(60);
/// Long enough to find out that a server is dead and to go through the next one.
const CONNECT_WITHIN: Duration = Duration::from_secs(60);
const ANSWER_WITHIN: Duration = Duration::from_secs(10);
const ALERTS_WITHIN: Duration = Duration::from_secs(30);
const START_WITHIN: Duration = Duration::from_secs(30);
const MEASURED_WITHIN: Duration = Duration::from_secs(10);
/// Of the log of a failed Job; a notification has little room.
const LOG_LINES: i64 = 3;
const LOG_LENGTH: usize = 200;
/// As for servers: one that said no is left alone, or it may block this address.
const AFTER_REFUSAL: Duration = Duration::from_secs(30 * 60);
const AT_ONCE: usize = 4;
/// Looks without an answer before it is told: a short loss is not news.
const MISSES: u32 = 2;
const VOLUME_UNMEASURED: u32 = 30;
/// What a dying server would stop changes with a deploy, not from minute to minute.
const OUTAGE_EVERY: Duration = Duration::from_secs(10 * 60);
/// Looks for which something that would stop is kept in mind when it is not seen: a pod that
/// restarts, or a list that could not be read, must not make it news again.
const OUTAGE_UNSEEN: u32 = 6;
const CLEAN_EVERY: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct ClusterMonitor {
    /// By cluster id: what is wrong now. A cluster that was not looked at yet is not in it.
    problems: Mutex<HashMap<String, Vec<String>>>,
    refused: Mutex<HashMap<String, (Instant, String)>>,
    wake: Notify,
}

pub type SharedClusterMonitor = Arc<ClusterMonitor>;

impl ClusterMonitor {
    pub async fn problems(&self) -> HashMap<String, Vec<String>> {
        self.problems.lock().await.clone()
    }

    /// The cluster was edited: what was known about it no longer counts.
    pub async fn look_again(&self, cluster_id: &str) {
        self.refused.lock().await.remove(cluster_id);
        self.problems.lock().await.remove(cluster_id);
        self.wake.notify_one();
    }
}

#[derive(Debug, Clone)]
enum Failure {
    Network(String),
    /// It answered and said no, or there is nothing to sign in with.
    Refused(String),
}

impl Failure {
    fn text(&self) -> &str {
        match self {
            Failure::Network(text) | Failure::Refused(text) => text,
        }
    }
}

struct Seen {
    snapshot: Snapshot,
    metrics: Option<MetricsSnapshot>,
    /// By fingerprint. `None` = there is no Alertmanager, or it did not answer.
    alerts: Option<BTreeMap<String, String>>,
}

/// What was wrong with a cluster, kept from look to look.
#[derive(Default)]
struct Memory {
    tracker: Tracker,
    alerts: Tracker,
    /// By node: what is over its limit, and for how many looks.
    nodes: HashMap<String, (BTreeMap<String, String>, BTreeMap<&'static str, u32>)>,
    /// By claim: the text of a volume over the limit, and for how many looks it was not measured.
    volumes: BTreeMap<String, (String, u32)>,
    outage: Outage,
    misses: u32,
    told_down: bool,
}

/// What would stop if a server died.
#[derive(Default)]
struct Outage {
    tracker: Tracker,
    /// By key: the text, and for how many looks it was not seen.
    kept: BTreeMap<String, (String, u32)>,
    looked: Option<Instant>,
}

impl Outage {
    fn news(&mut self, serious: BTreeMap<String, String>) -> Vec<String> {
        for (_, unseen) in self.kept.values_mut() {
            *unseen += 1;
        }
        self.kept.extend(serious.into_iter().map(|(key, text)| (key, (text, 0))));
        self.kept.retain(|_, (_, unseen)| *unseen <= OUTAGE_UNSEEN);
        self.tracker.news(&self.kept.iter().map(|(key, (text, _))| (key.clone(), text.clone())).collect())
    }
}

impl Memory {
    fn missed(&mut self, why: &str) -> Option<String> {
        self.misses += 1;
        (self.misses >= MISSES && !std::mem::replace(&mut self.told_down, self.misses >= MISSES))
            .then(|| format!("The cluster does not answer: {why}"))
    }

    fn answered(&mut self) -> Option<String> {
        self.misses = 0;
        std::mem::take(&mut self.told_down).then(|| "The cluster answers again".to_string())
    }

    /// The disk limit counts for volumes too. A volume is only measured while a pod runs with it,
    /// so one whose pod restarts again and again must not count as better each time.
    fn full_volumes(&mut self, metrics: &MetricsSnapshot, limits: &Limits) {
        for (_, unmeasured) in self.volumes.values_mut() {
            *unmeasured += 1;
        }
        self.volumes.retain(|_, (_, unmeasured)| *unmeasured <= VOLUME_UNMEASURED);
        for volume in &metrics.volumes {
            let claim = format!("{}/{}", volume.namespace, volume.claim);
            let limit = limits.disk.map(|limit| if self.volumes.contains_key(&claim) { limit - FINE_AGAIN } else { limit });
            match volumes::percent(volume).filter(|used| limit.is_some_and(|limit| *used >= limit)) {
                Some(used) => self.volumes.insert(claim.clone(), (format!("Volume {claim} is {used:.0}% full"), 0)),
                None => self.volumes.remove(&claim),
            };
        }
    }

    /// Everything that is wrong, by a key that stays the same while the text changes.
    fn problems(&mut self, seen: &Seen, limits: &Limits) -> BTreeMap<String, String> {
        let mut all = problems(&seen.snapshot);
        // One message, not one for each kind of object: a token that ended stops them all.
        // A right that was never given is not trouble.
        if let Some(error) = seen.snapshot.errors.iter().find(|e| !e.to_lowercase().contains("forbidden")) {
            all.insert("read".to_string(), format!("A part of the cluster cannot be read: {error}"));
        }
        // Without a measurement what was over its limit is not known to be better.
        if let Some(metrics) = seen.metrics.as_ref().filter(|m| m.error.is_none()) {
            self.nodes.retain(|name, _| metrics.nodes.iter().any(|n| &n.name == name));
            for node in &metrics.nodes {
                let (before, busy) = self.nodes.entry(node.name.clone()).or_default();
                *before = usage_problems(node, limits, before, busy);
            }
        }
        if let Some(metrics) = &seen.metrics {
            self.full_volumes(metrics, limits);
        }
        all.extend(self.volumes.iter().map(|(claim, (text, _))| (format!("volume:{claim}"), text.clone())));
        for (name, (over, _)) in &self.nodes {
            for (key, text) in over {
                all.insert(format!("node:{name}:{key}"), format!("Node {name}: {text}"));
            }
        }
        all
    }
}

async fn connect(pool: &DbPool, clusters: &SharedClusterManager, cluster: &Cluster) -> Result<(), Failure> {
    // The keychain may wait for the person, so it is asked outside the time limit.
    if cluster.access_kind == ACCESS_SSH_TUNNEL {
        let servers = access::ways_in(pool, cluster).await.map_err(Failure::Refused)?;
        let account = cluster.remote_kubeconfig_path.is_none().then(|| kubeconfig_account(cluster.connection_id()));
        tokio::task::spawn_blocking(move || {
            servers.iter().try_for_each(server_service::credential_ready)?;
            account.map_or(Ok(None), |account| secrets::get_string(&account)).map(|_| ())
        })
        .await
        .map_err(|e| Failure::Refused(e.to_string()))?
        .map_err(Failure::Refused)?;
    }
    match tokio::time::timeout(CONNECT_WITHIN, clusters.get(pool, &cluster.id)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) if is_refusal(&e) => Err(Failure::Refused(e)),
        Ok(Err(e)) => Err(Failure::Network(e)),
        Err(_) => Err(Failure::Network(format!("no answer in {} s", CONNECT_WITHIN.as_secs()))),
    }
}

/// The end of the log of a failed Job, when `text` is about one.
async fn job_log(conn: &ClusterConn, snapshot: &Snapshot, text: &str) -> Option<String> {
    let job = snapshot
        .workloads
        .iter()
        .find(|w| w.kind == "Job" && w.status == "failed" && text.starts_with(&format!("{}/{}: ", w.namespace, w.name)))?;
    let pod = job.instances.iter().max_by_key(|pod| pod.started_at.clone())?;
    let container = pod.containers.first().map(|c| c.name.clone());
    let log = tokio::time::timeout(ANSWER_WITHIN, logs::last_lines(&conn.client, &pod.namespace, &pod.name, container, LOG_LINES));
    let log = log.await.ok()?.ok()?;
    let start = log.trim().char_indices().rev().nth(LOG_LENGTH - 1).map_or(0, |(at, _)| at);
    Some(log.trim()[start..].to_string()).filter(|log| !log.is_empty())
}

async fn look(
    emitter: &Emitter,
    pool: &DbPool,
    clusters: &SharedClusterManager,
    watches: &SharedWatchManager,
    monitor: &ClusterMonitor,
    cluster: &Cluster,
) -> Result<Seen, Failure> {
    if clusters.connected(&cluster.id).await.is_none() {
        if let Some((at, why)) = monitor.refused.lock().await.get(&cluster.id) {
            if at.elapsed() < AFTER_REFUSAL {
                return Err(Failure::Refused(why.clone()));
            }
        }
        let connected = connect(pool, clusters, cluster).await;
        let mut refused = monitor.refused.lock().await;
        match &connected {
            Err(Failure::Refused(why)) => refused.insert(cluster.id.clone(), (Instant::now(), why.clone())),
            _ => refused.remove(&cluster.id),
        };
        connected?;
    }
    let conn = clusters
        .connected(&cluster.id)
        .await
        .ok_or_else(|| Failure::Network("the connection was closed".to_string()))?;
    // A watch keeps its last state when the cluster goes away, so ask the cluster itself.
    tokio::time::timeout(ANSWER_WITHIN, conn.client.apiserver_version())
        .await
        .map_err(|_| Failure::Network(format!("no answer in {} s", ANSWER_WITHIN.as_secs())))?
        .map_err(|e| match e {
            // Its own text is "ServiceError: client error (Connect)".
            kube::Error::Service(_) => Failure::Network("no connection to its API".to_string()),
            e => Failure::Network(e.to_string()),
        })?;
    let handle = tokio::time::timeout(START_WITHIN, watches.ensure(conn.clone(), emitter.clone()))
        .await
        .map_err(|_| Failure::Network(format!("no answer in {} s", START_WITHIN.as_secs())))?;
    // A disk that is full already must be known at the first look, or it would be told as news.
    let _ = tokio::time::timeout(MEASURED_WITHIN, async {
        while handle.metrics().is_none() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await;
    // A copy of a branch may well be broken: that is what it is for.
    let copies = previews(&conn).await;
    let alerts = match tokio::time::timeout(ALERTS_WITHIN, monitoring::firing(pool, &conn)).await {
        Ok(Ok(Some(firing))) => Some(
            firing
                .into_iter()
                .filter(|a| !a.labels.get("namespace").is_some_and(|namespace| copies.contains(namespace)))
                .map(|a| {
                    let text = if a.summary.is_empty() { a.name } else { format!("{}: {}", a.name, a.summary) };
                    (a.fingerprint, text)
                })
                .collect(),
        ),
        _ => None,
    };
    let (mut snapshot, mut metrics) = (handle.snapshot(), handle.metrics());
    snapshot.workloads.retain(|workload| !copies.contains(&workload.namespace));
    if let Some(metrics) = &mut metrics {
        metrics.volumes.retain(|volume| !copies.contains(&volume.namespace));
    }
    Ok(Seen { snapshot, metrics, alerts })
}

async fn previews(conn: &ClusterConn) -> BTreeSet<String> {
    crate::cluster::previews::copies::namespaces(&conn.client).await.unwrap_or_default()
}

async fn outage_news(app: &AppHandle, pool: &DbPool, clusters: &SharedClusterManager, watches: &SharedWatchManager, cluster_id: &str, outage: &mut Outage) -> Vec<String> {
    let (Some(conn), Some(handle)) = (clusters.connected(cluster_id).await, watches.get(cluster_id).await) else { return Vec::new() };
    let (backups, inputs) = (crate::backup::commands::copies_folder(app), handle.inputs().without(&previews(&conn).await));
    match tokio::time::timeout(START_WITHIN, crate::k8s::outage::look(pool, &conn, &inputs, Vec::new(), &backups)).await {
        Ok(Ok(report)) => outage.news(report.serious()),
        // The page says why it does not work.
        _ => Vec::new(),
    }
}

pub async fn watch(
    app: AppHandle,
    pool: DbPool,
    clusters: SharedClusterManager,
    watches: SharedWatchManager,
    monitor: SharedClusterMonitor,
) {
    let emitter: Emitter = Arc::new(app.clone());
    let mut memories: HashMap<String, Memory> = HashMap::new();
    let mut offline = Tracker::default();
    let mut cleaned: Option<Instant> = None;
    tokio::time::sleep(Duration::from_secs(5)).await;
    loop {
        if cleaned.is_none_or(|at| at.elapsed() > CLEAN_EVERY) {
            volumes::forget_old(&pool).await;
            history::forget_old(&pool).await;
            cleaned = Some(Instant::now());
        }
        // Not told apart from "none": the next look will.
        let watched: Vec<Cluster> =
            repository::list(&pool).await.unwrap_or_default().into_iter().filter(|c| c.monitored && c.part_of.is_none()).collect();
        let known = |id: &String| watched.iter().any(|c| &c.id == id);
        memories.retain(|id, _| known(id));
        monitor.problems.lock().await.retain(|id, _| known(id));

        let seen: Vec<(Cluster, Result<Seen, Failure>)> = futures::stream::iter(watched)
            .map(|cluster| {
                let (emitter, pool, clusters, watches, monitor) = (&emitter, &pool, &clusters, &watches, &monitor);
                async move {
                    let seen = look(emitter, pool, clusters, watches, monitor, &cluster).await;
                    (cluster, seen)
                }
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;

        // Every cluster at once is this computer's connection, not the clusters.
        let no_network = seen.len() > 1 && seen.iter().all(|(_, s)| matches!(s, Err(Failure::Network(_))));
        let mut wrong = BTreeMap::new();
        if no_network {
            wrong.insert(
                "offline".to_string(),
                "None of your clusters answers. Check this computer's connection.".to_string(),
            );
        }
        for text in offline.news(&wrong) {
            notify::send(&app, "No connection", &text);
        }

        for (cluster, seen) in &seen {
            let memory = memories.entry(cluster.id.clone()).or_default();
            let now = match seen {
                Ok(seen) => {
                    if let Some(text) = memory.answered() {
                        notify::send(&app, &cluster.name, &text);
                    }
                    if let Some(metrics) = &seen.metrics {
                        volumes::record(&pool, &cluster.id, &metrics.volumes).await;
                        history::record(&pool, &cluster.id, metrics).await;
                    }
                    let limits = limits::of(&pool, Owner::Cluster, &cluster.id).await;
                    let current = memory.problems(seen, &limits);
                    for mut text in memory.tracker.news(&current) {
                        if let Some(conn) = clusters.connected(&cluster.id).await {
                            if let Some(log) = job_log(&conn, &seen.snapshot, &text).await {
                                text = format!("{text}\n{log}");
                            }
                        }
                        notify::send(&app, &format!("{}: cluster in trouble", cluster.name), &text);
                    }
                    if let Some(alerts) = &seen.alerts {
                        for text in memory.alerts.news(alerts) {
                            notify::send(&app, &format!("{}: alert", cluster.name), &text);
                        }
                    }
                    // While a server is away its apps are together on the others, which is no news.
                    let all_there = seen.snapshot.nodes.iter().all(|n| n.ready);
                    if all_there && memory.outage.looked.is_none_or(|at| at.elapsed() > OUTAGE_EVERY) {
                        memory.outage.looked = Some(Instant::now());
                        for text in outage_news(&app, &pool, &clusters, &watches, &cluster.id, &mut memory.outage).await {
                            notify::send(&app, &format!("{}: weaker if a server dies", cluster.name), &text);
                        }
                    }
                    current.into_values().collect()
                }
                Err(failure) => {
                    if !no_network {
                        if let Some(text) = memory.missed(failure.text()) {
                            notify::send(&app, &format!("{}: cluster in trouble", cluster.name), &text);
                        }
                    }
                    vec!["The cluster does not answer".to_string()]
                }
            };
            monitor.problems.lock().await.insert(cluster.id.clone(), now);
        }
        tray::refresh(&app).await;

        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = monitor.wake.notified() => {}
        }
    }
}

#[tauri::command]
pub async fn set_cluster_monitored(
    pool: State<'_, DbPool>,
    monitor: State<'_, SharedClusterMonitor>,
    cluster_id: String,
    monitored: bool,
) -> CmdResult<()> {
    sqlx::query("UPDATE clusters SET monitored = ? WHERE id = ?")
        .bind(monitored)
        .bind(&cluster_id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    monitor.look_again(&cluster_id).await;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/health/watch.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/feature/health/watch.rs"]
mod feature_tests;
