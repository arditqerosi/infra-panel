//! CPU, memory and disk of the watched servers over time, from the background look.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::monitoring::Series;
use crate::runtime::model::NodeUsage;
use chrono::Utc;
use std::collections::BTreeMap;
use tauri::State;

const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;
/// About as many points as a chart is wide.
const POINTS: i64 = 300;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS server_metrics (
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            at INTEGER NOT NULL,
            cpu REAL,
            memory REAL,
            disk REAL,
            PRIMARY KEY (server_id, at)
        ) WITHOUT ROWID",
    )
    .execute(pool)
    .await?;
    Ok(())
}

fn percent(used: Option<i64>, capacity: Option<i64>) -> Option<f64> {
    let (used, capacity) = (used?, capacity?);
    (capacity > 0).then(|| (used as f64 * 100.0 / capacity as f64).clamp(0.0, 100.0))
}

/// A failed write is no reason to stop watching.
pub async fn record(pool: &DbPool, server_id: &str, host: &NodeUsage) {
    let _ = sqlx::query("INSERT OR REPLACE INTO server_metrics (server_id, at, cpu, memory, disk) VALUES (?, ?, ?, ?, ?)")
        .bind(server_id)
        .bind(Utc::now().timestamp())
        .bind(percent(host.cpu_m, host.cpu_capacity_m))
        .bind(percent(host.mem_bytes, host.mem_capacity))
        .bind(percent(host.disk_used, host.disk_capacity))
        .execute(pool)
        .await;
}

pub async fn forget_old(pool: &DbPool) {
    let _ = sqlx::query("DELETE FROM server_metrics WHERE at < ?")
        .bind(Utc::now().timestamp() - KEEP_SECONDS)
        .execute(pool)
        .await;
}

/// Time, CPU, memory, disk.
type Row = (i64, Option<f64>, Option<f64>, Option<f64>);

/// Averages over equal stretches of time, the stretch at least the minute between two looks.
async fn read(pool: &DbPool, server_id: &str, minutes: i64, now: i64) -> Result<Vec<Series>, String> {
    let seconds = minutes.clamp(1, KEEP_SECONDS / 60) * 60;
    let stretch = (seconds / POINTS).max(60);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT at / ?1 * ?1, AVG(cpu), AVG(memory), AVG(disk) FROM server_metrics
         WHERE server_id = ?2 AND at >= ?3 GROUP BY 1 ORDER BY 1",
    )
    .bind(stretch)
    .bind(server_id)
    .bind(now - seconds)
    .fetch_all(pool)
    .await
    .map_err(map_err)?;
    let line = |name: &str, value: fn(&Row) -> Option<f64>| Series {
        labels: BTreeMap::from([("name".to_string(), name.to_string())]),
        points: rows.iter().filter_map(|row| Some((row.0 as f64, value(row)?))).collect(),
    };
    Ok([line("CPU", |r| r.1), line("Memory", |r| r.2), line("Disk", |r| r.3)]
        .into_iter()
        .filter(|series| !series.points.is_empty())
        .collect())
}

#[tauri::command]
pub async fn server_history(pool: State<'_, DbPool>, server_id: String, minutes: i64) -> CmdResult<Vec<Series>> {
    read(pool.inner(), &server_id, minutes, Utc::now().timestamp()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn history_is_averaged_and_old_values_go() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
        let now = Utc::now().timestamp() / 3600 * 3600;
        for (at, cpu, disk) in [(now - 60, Some(10.0), 50.0), (now - 120, None, 50.0), (now - 7200, Some(90.0), 40.0), (now - KEEP_SECONDS - 7200, Some(1.0), 1.0)] {
            sqlx::query("INSERT INTO server_metrics (server_id, at, cpu, disk) VALUES ('s', ?, ?, ?)").bind(at).bind(cpu).bind(disk).execute(&pool).await.unwrap();
        }
        let hour = read(&pool, "s", 60, now).await.unwrap();
        let names: Vec<_> = hour.iter().map(|s| s.labels["name"].as_str()).collect();
        // Nothing was measured of the memory.
        assert_eq!(names, vec!["CPU", "Disk"]);
        assert_eq!(hour[0].points, vec![((now - 60) as f64, 10.0)]);
        assert_eq!(hour[1].points.len(), 2);
        // 30 days: stretches of 2.4 hours.
        assert!(read(&pool, "s", 43200, now).await.unwrap()[1].points.len() <= 2);

        forget_old(&pool).await;
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM server_metrics").fetch_one(&pool).await.unwrap();
        assert_eq!(left, 3);
        record(&pool, "s", &NodeUsage { mem_bytes: Some(1), mem_capacity: Some(4), ..Default::default() }).await;
        assert_eq!(read(&pool, "s", 60, now).await.unwrap().iter().find(|s| s.labels["name"] == "Memory").unwrap().points[0].1, 25.0);
    }
}
