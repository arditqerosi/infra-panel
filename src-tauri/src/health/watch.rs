//! Watches the clusters whose switch "Watch" is on, from the start of the app: does the cluster
//! answer, is a workload or a node in trouble, does an alert fire.

use super::{problems, Tracker};
use crate::events::Emitter;
use crate::k8s::{history, logs, volumes};
use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::repository;
use crate::cluster::service::{kubeconfig_account, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::k8s::watch::SharedWatchManager;
use crate::limits::{self, Limits, Owner};
use crate::runtime::model::{MetricsSnapshot, Snapshot};
use crate::server::monitor::{usage_problems, FINE_AGAIN};
use crate::server::service as server_service;
use crate::{monitoring, notify, secrets, tray};
use futures::StreamExt;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use tokio::sync::{Mutex, Notify};

const EVERY: Duration = Duration::from_secs(60);
const CONNECT_WITHIN: Duration = Duration::from_secs(45);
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
    misses: u32,
    told_down: bool,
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
        let server_id = cluster.server_id.as_deref().unwrap_or_default();
        let server = server_service::find(pool, server_id).await.map_err(Failure::Refused)?;
        let account = cluster.remote_kubeconfig_path.is_none().then(|| kubeconfig_account(&cluster.id));
        tokio::task::spawn_blocking(move || {
            server_service::credential_ready(&server)?;
            account.map_or(Ok(None), |account| secrets::get_string(&account)).map(|_| ())
        })
        .await
        .map_err(|e| Failure::Refused(e.to_string()))?
        .map_err(Failure::Refused)?;
    }
    match tokio::time::timeout(CONNECT_WITHIN, clusters.get(pool, &cluster.id)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) if ["Authentication failed", "host key", "Bad kubeconfig", "No kubeconfig"].iter().any(|no| e.contains(no)) => {
            Err(Failure::Refused(e))
        }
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
    let alerts = match tokio::time::timeout(ALERTS_WITHIN, monitoring::firing(pool, &conn)).await {
        Ok(Ok(Some(firing))) => Some(
            firing
                .into_iter()
                .map(|a| {
                    let text = if a.summary.is_empty() { a.name } else { format!("{}: {}", a.name, a.summary) };
                    (a.fingerprint, text)
                })
                .collect(),
        ),
        _ => None,
    };
    Ok(Seen { snapshot: handle.snapshot(), metrics: handle.metrics(), alerts })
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
            repository::list(&pool).await.unwrap_or_default().into_iter().filter(|c| c.monitored).collect();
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
mod tests {
    use super::*;
    use crate::runtime::model::{NodeInfo, NodeUsage, VolumeUsage};

    fn seen(ready: bool, pressure: &[&str], disk: i64, errors: &[&str]) -> Seen {
        Seen {
            snapshot: Snapshot {
                nodes: vec![NodeInfo {
                    name: "prod-1".into(),
                    ready,
                    pressure: pressure.iter().map(|p| p.to_string()).collect(),
                    ..Default::default()
                }],
                errors: errors.iter().map(|e| e.to_string()).collect(),
                ..Default::default()
            },
            metrics: Some(MetricsSnapshot {
                nodes: vec![NodeUsage {
                    name: "prod-1".into(),
                    disk_used: Some(disk),
                    disk_capacity: Some(100),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            alerts: None,
        }
    }

    #[test]
    fn a_loss_is_told_once_and_so_is_the_return() {
        let mut memory = Memory::default();
        assert_eq!(memory.missed("x"), None, "a short loss");
        assert_eq!(memory.answered(), None);
        assert_eq!(memory.missed("x"), None);
        assert!(memory.missed("x").is_some_and(|text| text.contains("does not answer")));
        assert_eq!(memory.missed("x"), None);
        assert!(memory.answered().is_some());
        assert_eq!(memory.answered(), None);
    }

    #[test]
    fn nodes_in_trouble_are_problems() {
        let mut memory = Memory::default();
        let mut texts = |seen| memory.problems(&seen, &Limits::default()).into_values().collect::<Vec<_>>();
        assert!(texts(seen(true, &[], 40, &[])).is_empty());
        assert_eq!(texts(seen(false, &[], 40, &[])), vec!["Node prod-1 is not ready"]);
        assert_eq!(texts(seen(true, &["disk"], 40, &[])), vec!["Node prod-1 is short of disk"]);
        assert_eq!(texts(seen(true, &[], 95, &[])), vec!["Node prod-1: Disk is 95% full"]);
        assert_eq!(texts(seen(true, &[], 88, &[])).len(), 1, "still near the limit");
        assert_eq!(texts(seen(true, &[], 40, &["pods: Unauthorized", "nodes: Unauthorized"])).len(), 1, "one message");
        assert!(texts(seen(true, &[], 40, &["nodes is forbidden: User"])).is_empty(), "a right that was not given");
    }

    #[test]
    fn a_failed_measurement_does_not_clear_a_full_disk() {
        let mut memory = Memory::default();
        assert_eq!(memory.problems(&seen(true, &[], 95, &[]), &Limits::default()).len(), 1);
        let mut unmeasured = seen(true, &[], 40, &[]);
        unmeasured.metrics = Some(MetricsSnapshot { error: Some("timed out".into()), ..Default::default() });
        assert_eq!(memory.problems(&unmeasured, &Limits::default()).len(), 1);
        assert!(memory.problems(&seen(true, &[], 40, &[]), &Limits::default()).is_empty());
    }

    #[test]
    fn a_full_volume_stays_told_while_its_pod_restarts() {
        let mut memory = Memory::default();
        let with = |used: Option<i64>| {
            let mut seen = seen(true, &[], 40, &[]);
            seen.metrics.as_mut().unwrap().volumes = used
                .map(|used| VolumeUsage { namespace: "shop".into(), claim: "data".into(), used, capacity: 100, on_node_disk: false })
                .into_iter()
                .collect();
            seen
        };
        let mut texts = |used: Option<i64>| memory.problems(&with(used), &Limits::default()).into_values().collect::<Vec<_>>();
        assert!(texts(Some(80)).is_empty());
        assert_eq!(texts(Some(95)), vec!["Volume shop/data is 95% full"]);
        assert_eq!(texts(None).len(), 1, "not measured");
        assert_eq!(texts(Some(88)).len(), 1, "near the limit");
        assert!(texts(Some(50)).is_empty());
        texts(Some(95));
        assert!((0..40).map(|_| texts(None).len()).last() == Some(0), "gone for good");
    }

    /// PANEL_TEST_STOP is the container that serves the API of the test cluster. It is stopped and
    /// started again, so it must be a cluster that nothing else uses.
    #[tokio::test]
    #[ignore]
    async fn live_38_watches_a_cluster_that_goes_away_and_comes_back() {
        use crate::live_tests;
        use kube::api::{DeleteParams, PostParams};
        let Ok(container) = std::env::var("PANEL_TEST_STOP") else { return };
        let docker = |action: &str| {
            assert!(std::process::Command::new("docker").args([action, &container]).status().unwrap().success());
        };
        let pool = live_tests::pool().await;
        let cluster = live_tests::cluster();
        repository::save(&pool, &cluster).await.unwrap();
        let (clusters, watches) = (SharedClusterManager::default(), SharedWatchManager::default());
        let monitor = ClusterMonitor::default();
        let emitter: Emitter = Arc::new(crate::events::testing::Collector::default());
        let see = || look(&emitter, &pool, &clusters, &watches, &monitor, &cluster);
        let mut memory = Memory::default();

        let first = see().await.unwrap_or_else(|e| panic!("{}", e.text()));
        assert!(first.metrics.as_ref().is_some_and(|m| m.error.is_none() && !m.nodes.is_empty()), "measured at the first look");
        assert!(first.snapshot.nodes[0].ready && first.snapshot.nodes[0].pressure.is_empty());
        let low = Limits { cpu: None, memory: None, disk: Some(1.0) };
        assert!(memory.problems(&first, &low).values().any(|text| text.contains("Disk is")));

        let conn = clusters.connected(&cluster.id).await.unwrap();
        let jobs = kube::Api::<k8s_openapi::api::batch::v1::Job>::namespaced(conn.client.clone(), "default");
        let job = serde_norway::from_str(
            r#"
metadata: { name: watch-fails }
spec:
  backoffLimit: 0
  template:
    spec:
      restartPolicy: Never
      containers:
        - { name: main, image: "alpine:3", imagePullPolicy: IfNotPresent, command: [sh, -c, "echo cannot reach the database; exit 3"] }
"#,
        )
        .unwrap();
        jobs.create(&PostParams::default(), &job).await.unwrap();
        let mut told = None;
        for _ in 0..60 {
            let seen = see().await.unwrap_or_else(|e| panic!("{}", e.text()));
            if let Some(text) = memory.problems(&seen, &low).get("Job/default/watch-fails").cloned() {
                told = Some((text.clone(), job_log(&conn, &seen.snapshot, &text).await));
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        println!("{told:?}");
        jobs.delete("watch-fails", &DeleteParams::background()).await.unwrap();
        assert_eq!(told.unwrap().1.as_deref(), Some("cannot reach the database"));

        docker("stop");
        let gone = see().await.err().map(|e| e.text().to_string());
        println!("{gone:?}");
        docker("start");
        assert!(gone.is_some());
        assert_eq!(memory.missed("x"), None);
        assert!(memory.missed("x").is_some());
        let mut back = false;
        for _ in 0..40 {
            back = see().await.is_ok();
            if back {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert!(back, "it is seen again over the same connection");
        assert!(memory.answered().is_some());
    }
}
