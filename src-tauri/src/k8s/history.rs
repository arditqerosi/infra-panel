//! CPU and memory of the workloads, and the use of the nodes, over time: from the background look,
//! for a cluster without Prometheus.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::monitoring::Series;
use crate::runtime::model::{split_id, MetricsSnapshot};
use crate::server::history::days_until_full;
use chrono::Utc;
use serde::Serialize;
use std::collections::BTreeMap;
use tauri::State;

const KEEP_SECONDS: i64 = 7 * 24 * 60 * 60;
const EVERY_SECONDS: i64 = 5 * 60;
const HOUR: i64 = 60 * 60;
const POINTS: i64 = 300;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    for statement in [
        "CREATE TABLE IF NOT EXISTS workload_metrics (
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            at INTEGER NOT NULL,
            name TEXT NOT NULL,
            cpu REAL NOT NULL,
            memory REAL NOT NULL,
            PRIMARY KEY (cluster_id, at, name)
        ) WITHOUT ROWID",
        "CREATE TABLE IF NOT EXISTS node_metrics (
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            at INTEGER NOT NULL,
            name TEXT NOT NULL,
            cpu REAL,
            memory REAL,
            disk REAL,
            PRIMARY KEY (cluster_id, at, name)
        ) WITHOUT ROWID",
    ] {
        sqlx::query(statement).execute(pool).await?;
    }
    Ok(())
}

fn percent(used: Option<i64>, of: Option<i64>) -> Option<f64> {
    let of = of.filter(|of| *of > 0)?;
    Some((used? as f64 * 100.0 / of as f64).clamp(0.0, 100.0))
}

/// The pods of a workload together: they come and go, it stays.
fn by_workload(metrics: &MetricsSnapshot) -> BTreeMap<String, (f64, f64)> {
    let mut all: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for pod in &metrics.instances {
        let name = match pod.workload_id.as_deref().map(split_id) {
            Some(Ok((_, namespace, name))) => format!("{namespace}/{name}"),
            _ => format!("{}/{}", pod.namespace, pod.name),
        };
        let sum = all.entry(name).or_default();
        sum.0 += pod.cpu_m as f64 / 1000.0;
        sum.1 += pod.mem_bytes as f64;
    }
    all
}

/// Kept once in `EVERY_SECONDS`. A failed write is no reason to stop watching.
pub async fn record(pool: &DbPool, cluster_id: &str, metrics: &MetricsSnapshot) {
    let at = Utc::now().timestamp() / EVERY_SECONDS * EVERY_SECONDS;
    let known = sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM node_metrics WHERE cluster_id = ? AND at = ?)")
        .bind(cluster_id)
        .bind(at)
        .fetch_one(pool)
        .await;
    if metrics.error.is_some() || !matches!(known, Ok(false)) {
        return;
    }
    let Ok(mut transaction) = pool.begin().await else { return };
    for (name, (cpu, memory)) in by_workload(metrics) {
        let _ = sqlx::query("INSERT OR REPLACE INTO workload_metrics (cluster_id, at, name, cpu, memory) VALUES (?, ?, ?, ?, ?)")
            .bind(cluster_id)
            .bind(at)
            .bind(name)
            .bind(cpu)
            .bind(memory)
            .execute(&mut *transaction)
            .await;
    }
    for node in &metrics.nodes {
        let _ = sqlx::query("INSERT OR REPLACE INTO node_metrics (cluster_id, at, name, cpu, memory, disk) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(cluster_id)
            .bind(at)
            .bind(&node.name)
            .bind(percent(node.cpu_m, node.cpu_capacity_m))
            .bind(percent(node.mem_bytes, node.mem_capacity))
            .bind(percent(node.disk_used, node.disk_capacity))
            .execute(&mut *transaction)
            .await;
    }
    let _ = transaction.commit().await;
}

pub async fn forget_old(pool: &DbPool) {
    for table in ["workload_metrics", "node_metrics"] {
        let _ = sqlx::query(&format!("DELETE FROM {table} WHERE at < ?")).bind(Utc::now().timestamp() - KEEP_SECONDS).execute(pool).await;
    }
}

#[derive(Debug, Default, Serialize)]
pub struct ClusterHistory {
    /// Cores
    pub workload_cpu: Vec<Series>,
    /// Bytes
    pub workload_memory: Vec<Series>,
    /// Percent
    pub node_cpu: Vec<Series>,
    pub node_memory: Vec<Series>,
    pub node_disk: Vec<Series>,
    /// In how many days a node's disk is full, for those that fill up.
    pub disk_full: BTreeMap<String, f64>,
}

async fn lines(pool: &DbPool, table: &str, column: &str, cluster_id: &str, since: i64, stretch: i64) -> Result<Vec<Series>, String> {
    let rows: Vec<(String, i64, f64)> = sqlx::query_as(&format!(
        "SELECT name, at / ?1 * ?1, AVG({column}) FROM {table}
         WHERE cluster_id = ?2 AND at >= ?3 AND {column} IS NOT NULL GROUP BY 1, 2 ORDER BY 1, 2"
    ))
    .bind(stretch)
    .bind(cluster_id)
    .bind(since)
    .fetch_all(pool)
    .await
    .map_err(map_err)?;
    let mut series: Vec<Series> = Vec::new();
    for (name, at, value) in rows {
        if series.last().is_none_or(|last| last.labels["name"] != name) {
            series.push(Series { labels: BTreeMap::from([("name".to_string(), name)]), points: Vec::new() });
        }
        if let Some(last) = series.last_mut() {
            last.points.push((at as f64, value));
        }
    }
    Ok(series)
}

async fn read(pool: &DbPool, cluster_id: &str, minutes: i64) -> Result<ClusterHistory, String> {
    let (now, seconds) = (Utc::now().timestamp(), minutes.clamp(1, KEEP_SECONDS / 60) * 60);
    let stretch = (seconds / POINTS).max(EVERY_SECONDS);
    let get = |table, column| lines(pool, table, column, cluster_id, now - seconds, stretch);
    let week = lines(pool, "node_metrics", "disk", cluster_id, now - KEEP_SECONDS, HOUR).await?;
    Ok(ClusterHistory {
        workload_cpu: get("workload_metrics", "cpu").await?,
        workload_memory: get("workload_metrics", "memory").await?,
        node_cpu: get("node_metrics", "cpu").await?,
        node_memory: get("node_metrics", "memory").await?,
        node_disk: get("node_metrics", "disk").await?,
        disk_full: week.iter().filter_map(|node| Some((node.labels["name"].clone(), days_until_full(&node.points)?))).collect(),
    })
}

#[tauri::command]
pub async fn cluster_history(pool: State<'_, DbPool>, cluster_id: String, minutes: i64) -> CmdResult<ClusterHistory> {
    read(pool.inner(), &cluster_id, minutes).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::model::{InstanceUsage, NodeUsage};

    #[tokio::test]
    async fn the_pods_of_a_workload_are_one_line_and_a_growing_disk_is_told() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
        let pod = |name: &str| InstanceUsage { namespace: "shop".into(), name: name.into(), workload_id: Some("Deployment/shop/web".into()), cpu_m: 250, mem_bytes: 10, ..Default::default() };
        let node = NodeUsage { name: "n1".into(), cpu_m: Some(1000), cpu_capacity_m: Some(4000), ..Default::default() };
        let metrics = MetricsSnapshot { instances: vec![pod("web-a"), pod("web-b")], nodes: vec![node], ..Default::default() };
        record(&pool, "c", &metrics).await;
        // A second look in the same five minutes adds nothing.
        record(&pool, "c", &MetricsSnapshot { instances: vec![pod("web-a")], ..metrics.clone() }).await;
        let found = read(&pool, "c", 60).await.unwrap();
        assert_eq!((found.workload_cpu.len(), found.workload_cpu[0].labels["name"].as_str(), found.workload_cpu[0].points[0].1), (1, "shop/web", 0.5));
        assert_eq!((found.workload_memory[0].points[0].1, found.node_cpu[0].points[0].1), (20.0, 25.0));
        assert!(found.node_disk.is_empty() && found.disk_full.is_empty());

        let now = Utc::now().timestamp() / HOUR * HOUR;
        for hour in 0..72 {
            sqlx::query("INSERT INTO node_metrics (cluster_id, at, name, disk) VALUES ('c', ?, 'n2', ?)").bind(now - hour * HOUR).bind(80.0 - hour as f64 * 0.1).execute(&pool).await.unwrap();
        }
        let days = read(&pool, "c", 60).await.unwrap().disk_full["n2"];
        assert!((7.0..10.0).contains(&days), "{days}");
    }
}
