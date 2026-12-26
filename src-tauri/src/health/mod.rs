//! How every cluster is doing, for the list of clusters, and a notification when an open one
//! gets worse.

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::watch::SharedWatchManager;
use crate::monitoring;
use crate::notify;
use crate::pipeline::{model::PipelineRun, repository as runs};
use crate::runtime::kube::KubeRuntime;
use crate::runtime::model::Snapshot;
use crate::runtime::Runtime;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;
use tauri::{AppHandle, State};

const EVERY: Duration = Duration::from_secs(60);

const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// As much of a workload as the list of clusters draws.
#[derive(Debug, Serialize)]
pub struct WorkloadShape {
    pub id: String,
    pub name: String,
    pub desired: i32,
    pub ready: i32,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct ClusterHealth {
    pub workloads: usize,
    pub shapes: Vec<WorkloadShape>,
    pub nodes: usize,
    pub nodes_ready: usize,
    /// `namespace/name: why`
    pub problems: Vec<String>,
    /// Alerts that fire and are not silenced. `None` = the stack has no Alertmanager.
    pub alerts: Option<Vec<String>>,
    pub alerts_error: Option<String>,
    pub last_run: Option<PipelineRun>,
}

/// What is broken, by workload id. A rollout in progress is not a problem.
fn problems(snapshot: &Snapshot) -> BTreeMap<String, String> {
    snapshot
        .workloads
        .iter()
        .filter(|w| matches!(w.status.as_str(), "degraded" | "failed"))
        .map(|w| {
            let why = w
                .status_detail
                .clone()
                .unwrap_or_else(|| format!("{} of {} ready", w.ready, w.desired));
            (w.id.clone(), format!("{}/{}: {why}", w.namespace, w.name))
        })
        .collect()
}

#[tauri::command]
pub async fn cluster_health(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    cluster_id: String,
) -> CmdResult<ClusterHealth> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    // A running watch keeps its last state when the cluster goes away, so ask the cluster itself.
    tokio::time::timeout(ANSWER_WITHIN, conn.client.apiserver_version())
        .await
        .map_err(|_| format!("The cluster did not answer in {} s", ANSWER_WITHIN.as_secs()))?
        .map_err(|e| format!("The cluster does not answer: {e}"))?;
    let snapshot = match watches.get(&cluster_id).await {
        Some(watch) => watch.snapshot(),
        None => {
            let runtime = KubeRuntime {
                client: conn.client.clone(),
                namespaces: conn.cluster.namespace_list(),
            };
            runtime.workloads().await?
        }
    };
    if snapshot.workloads.is_empty() && !snapshot.errors.is_empty() {
        return Err(snapshot.errors.join("\n"));
    }
    let (alerts, alerts_error) = match monitoring::firing(pool.inner(), &conn).await {
        Ok(alerts) => (alerts.map(|alerts| alerts.into_iter().map(|a| a.name).collect()), None),
        Err(e) => (None, Some(e)),
    };
    Ok(ClusterHealth {
        workloads: snapshot.workloads.len(),
        shapes: snapshot
            .workloads
            .iter()
            .map(|w| WorkloadShape {
                id: w.id.clone(),
                name: w.name.clone(),
                desired: w.desired,
                ready: w.ready,
                status: w.status.clone(),
            })
            .collect(),
        nodes: snapshot.nodes.len(),
        nodes_ready: snapshot.nodes.iter().filter(|n| n.ready).count(),
        problems: problems(&snapshot).into_values().collect(),
        alerts,
        alerts_error,
        last_run: runs::list(pool.inner(), &cluster_id, 1, 0, "").await?.runs.into_iter().next(),
    })
}

/// Remembers what was already wrong, so only news is told.
#[derive(Default)]
pub(crate) struct Tracker {
    /// What was wrong when the app first looked, or was told already.
    known: HashSet<String>,
    /// Wrong at the last look only: a short blip is not told.
    waiting: HashSet<String>,
    started: bool,
}

impl Tracker {
    pub(crate) fn news(&mut self, current: &BTreeMap<String, String>) -> Vec<String> {
        // Gone means that it is told again should it come back.
        self.known.retain(|id| current.contains_key(id));
        if !self.started {
            self.started = true;
            self.known = current.keys().cloned().collect();
            return Vec::new();
        }
        let (told, waiting): (Vec<_>, Vec<_>) = current
            .iter()
            .filter(|(id, _)| !self.known.contains(*id))
            .partition(|(id, _)| self.waiting.contains(*id));
        self.waiting = waiting.into_iter().map(|(id, _)| id.clone()).collect();
        self.known.extend(told.iter().map(|(id, _)| (*id).clone()));
        told.into_iter().map(|(_, text)| text.clone()).collect()
    }
}

/// Looks at the clusters that were opened in this run of the app. The others are left alone: a
/// check must not connect to a cluster by itself.
pub async fn watch(app: AppHandle, pool: DbPool, clusters: SharedClusterManager, watches: SharedWatchManager) {
    let mut workloads: HashMap<String, Tracker> = HashMap::new();
    let mut alerts: HashMap<String, Tracker> = HashMap::new();
    loop {
        tokio::time::sleep(EVERY).await;
        for (id, handle) in watches.running().await {
            let Some(conn) = clusters.connected(&id).await else { continue };
            let name = conn.cluster.name.clone();
            for text in workloads.entry(id.clone()).or_default().news(&problems(&handle.snapshot())) {
                notify::send(&app, &format!("{name}: workload in trouble"), &text);
            }
            let Ok(Ok(Some(firing))) =
                tokio::time::timeout(Duration::from_secs(30), monitoring::firing(&pool, &conn)).await
            else {
                continue;
            };
            let firing = firing
                .into_iter()
                .map(|a| {
                    let text = if a.summary.is_empty() { a.name.clone() } else { format!("{}: {}", a.name, a.summary) };
                    (a.fingerprint, text)
                })
                .collect();
            for text in alerts.entry(id).or_default().news(&firing) {
                notify::send(&app, &format!("{name}: alert"), &text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(ids: &[&str]) -> BTreeMap<String, String> {
        ids.iter().map(|id| (id.to_string(), format!("{id} is down"))).collect()
    }

    #[test]
    fn only_lasting_news_is_told_and_only_once() {
        let mut tracker = Tracker::default();
        assert!(tracker.news(&wrong(&["old"])).is_empty(), "already wrong at the start");
        assert!(tracker.news(&wrong(&["old", "a", "blip"])).is_empty(), "seen once");
        assert_eq!(tracker.news(&wrong(&["old", "a"])), vec!["a is down"]);
        assert!(tracker.news(&wrong(&["old", "a"])).is_empty(), "told already");
        assert!(tracker.news(&wrong(&[])).is_empty());
        assert!(tracker.news(&wrong(&["a"])).is_empty());
        assert_eq!(tracker.news(&wrong(&["a"])), vec!["a is down"], "it came back");
    }
}
