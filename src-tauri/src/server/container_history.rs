//! CPU and memory of each container over time, from the background look.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::monitoring::Series;
use crate::runtime::model::InstanceUsage;
use chrono::Utc;
use serde::Serialize;
use std::collections::BTreeMap;
use tauri::State;

const KEEP_SECONDS: i64 = 7 * 24 * 60 * 60;
/// How often the containers are measured. `docker stats` costs the server more than the other looks.
pub const EVERY_SECONDS: i64 = 5 * 60;
const POINTS: i64 = 300;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS container_metrics (
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            at INTEGER NOT NULL,
            name TEXT NOT NULL,
            cpu REAL NOT NULL,
            memory REAL NOT NULL,
            PRIMARY KEY (server_id, at, name)
        ) WITHOUT ROWID",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// A failed write is no reason to stop watching.
pub async fn record(pool: &DbPool, server_id: &str, usage: &[InstanceUsage]) {
    let at = Utc::now().timestamp();
    let Ok(mut transaction) = pool.begin().await else { return };
    for container in usage {
        let _ = sqlx::query("INSERT OR REPLACE INTO container_metrics (server_id, at, name, cpu, memory) VALUES (?, ?, ?, ?, ?)")
            .bind(server_id)
            .bind(at)
            .bind(&container.name)
            // Percent of one core, as `docker stats` shows it.
            .bind(container.cpu_m as f64 / 10.0)
            .bind(container.mem_bytes as f64)
            .execute(&mut *transaction)
            .await;
    }
    let _ = transaction.commit().await;
}

pub async fn forget_old(pool: &DbPool) {
    let _ = sqlx::query("DELETE FROM container_metrics WHERE at < ?")
        .bind(Utc::now().timestamp() - KEEP_SECONDS)
        .execute(pool)
        .await;
}

#[derive(Debug, Default, Serialize)]
pub struct ContainerHistory {
    pub cpu: Vec<Series>,
    pub memory: Vec<Series>,
}

async fn read(pool: &DbPool, server_id: &str, minutes: i64, now: i64) -> Result<ContainerHistory, String> {
    let seconds = minutes.clamp(1, KEEP_SECONDS / 60) * 60;
    let stretch = (seconds / POINTS).max(EVERY_SECONDS);
    let rows: Vec<(String, i64, f64, f64)> = sqlx::query_as(
        "SELECT name, at / ?1 * ?1, AVG(cpu), AVG(memory) FROM container_metrics
         WHERE server_id = ?2 AND at >= ?3 GROUP BY 1, 2 ORDER BY 1, 2",
    )
    .bind(stretch)
    .bind(server_id)
    .bind(now - seconds)
    .fetch_all(pool)
    .await
    .map_err(map_err)?;
    let mut history = ContainerHistory::default();
    for (name, at, cpu, memory) in rows {
        if history.cpu.last().is_none_or(|series| series.labels["name"] != name) {
            let empty = || Series { labels: BTreeMap::from([("name".to_string(), name.clone())]), points: Vec::new() };
            history.cpu.push(empty());
            history.memory.push(empty());
        }
        if let (Some(cpus), Some(memories)) = (history.cpu.last_mut(), history.memory.last_mut()) {
            cpus.points.push((at as f64, cpu));
            memories.points.push((at as f64, memory));
        }
    }
    Ok(history)
}

#[tauri::command]
pub async fn container_history(pool: State<'_, DbPool>, server_id: String, minutes: i64) -> CmdResult<ContainerHistory> {
    read(pool.inner(), &server_id, minutes, Utc::now().timestamp()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_container_has_its_own_line() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
        let usage = |name: &str| InstanceUsage { name: name.into(), cpu_m: 1500, mem_bytes: 64, ..Default::default() };
        record(&pool, "s", &[usage("web"), usage("db")]).await;
        let found = read(&pool, "s", 60, Utc::now().timestamp()).await.unwrap();
        assert_eq!(found.cpu.iter().map(|s| s.labels["name"].as_str()).collect::<Vec<_>>(), vec!["db", "web"]);
        assert_eq!((found.cpu[0].points[0].1, found.memory[1].points[0].1), (150.0, 64.0));
    }
}
