//! When the state of a cluster is copied, and how the last scheduled copy went.

use crate::backup::schedule::{self, ScheduleState};
use crate::db::DbPool;
use crate::error::map_err;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct Settings {
    /// `daily`, `weekly`, or none
    pub schedule: Option<String>,
    pub hour: i64,
    /// A server's id
    pub copy_to: Option<String>,
}

/// On from the start: nobody misses these copies before the day they are needed.
impl Default for Settings {
    fn default() -> Self {
        Self { schedule: Some("daily".to_string()), hour: 3, copy_to: None }
    }
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS cluster_states (
            cluster_id TEXT PRIMARY KEY REFERENCES clusters(id) ON DELETE CASCADE,
            schedule TEXT,
            hour INTEGER NOT NULL,
            copy_to TEXT,
            since TEXT NOT NULL,
            tried_at TEXT,
            done_at TEXT,
            error TEXT
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn settings(pool: &DbPool, cluster_id: &str) -> Result<Settings, String> {
    let row = sqlx::query_as("SELECT schedule, hour, copy_to FROM cluster_states WHERE cluster_id = ?").bind(cluster_id).fetch_optional(pool).await.map_err(map_err)?;
    Ok(row.unwrap_or_default())
}

/// None before the first look of the schedule.
pub(super) async fn state(pool: &DbPool, cluster_id: &str) -> Result<Option<ScheduleState>, String> {
    sqlx::query_as("SELECT since, tried_at, done_at, error FROM cluster_states WHERE cluster_id = ?").bind(cluster_id).fetch_optional(pool).await.map_err(map_err)
}

async fn put(pool: &DbPool, cluster_id: &str, settings: &Settings, since: chrono::DateTime<chrono::Utc>) -> Result<(), String> {
    schedule::check(settings.schedule.as_deref(), settings.hour)?;
    sqlx::query(
        "INSERT INTO cluster_states (cluster_id, schedule, hour, copy_to, since) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(cluster_id) DO UPDATE SET
            since = CASE WHEN schedule IS excluded.schedule AND hour = excluded.hour THEN since ELSE excluded.since END,
            error = CASE WHEN schedule IS excluded.schedule AND hour = excluded.hour THEN error END,
            schedule = excluded.schedule, hour = excluded.hour, copy_to = excluded.copy_to",
    )
    .bind(cluster_id)
    .bind(&settings.schedule)
    .bind(settings.hour)
    .bind(&settings.copy_to)
    .bind(since.to_rfc3339())
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(map_err)
}

/// A schedule starts when it is set: a time that passed before is not made up for.
pub async fn save(pool: &DbPool, cluster_id: &str, settings: &Settings) -> Result<(), String> {
    put(pool, cluster_id, settings, chrono::Utc::now()).await
}

/// A cluster that nothing was set for. Its first copy is due at once.
pub(super) async fn start(pool: &DbPool, cluster_id: &str) -> Result<(), String> {
    put(pool, cluster_id, &Settings::default(), chrono::Utc::now() - chrono::Duration::days(2)).await
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/state/settings.rs"]
mod tests;
