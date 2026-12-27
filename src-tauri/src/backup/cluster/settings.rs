//! What is set for the backups of a cluster, and how the last scheduled one went.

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
    pub before_deploy: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { schedule: None, hour: 3, copy_to: None, before_deploy: false }
    }
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS cluster_backups (
            cluster_id TEXT PRIMARY KEY REFERENCES clusters(id) ON DELETE CASCADE,
            schedule TEXT,
            hour INTEGER NOT NULL DEFAULT 3,
            copy_to TEXT,
            before_deploy INTEGER NOT NULL DEFAULT 0,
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
    let row = sqlx::query_as("SELECT schedule, hour, copy_to, before_deploy FROM cluster_backups WHERE cluster_id = ?")
        .bind(cluster_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?;
    Ok(row.unwrap_or_default())
}

pub(super) async fn state(pool: &DbPool, cluster_id: &str) -> Result<Option<ScheduleState>, String> {
    sqlx::query_as("SELECT since, tried_at, done_at, error FROM cluster_backups WHERE cluster_id = ? AND schedule IS NOT NULL")
        .bind(cluster_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)
}

/// A schedule starts when it is set: a time that passed before is not made up for.
pub async fn save(pool: &DbPool, cluster_id: &str, settings: &Settings) -> Result<(), String> {
    schedule::check(settings.schedule.as_deref(), settings.hour)?;
    sqlx::query(
        "INSERT INTO cluster_backups (cluster_id, schedule, hour, copy_to, before_deploy, since) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(cluster_id) DO UPDATE SET
            since = CASE WHEN schedule IS excluded.schedule AND hour = excluded.hour THEN since ELSE excluded.since END,
            error = CASE WHEN schedule IS excluded.schedule AND hour = excluded.hour THEN error END,
            schedule = excluded.schedule, hour = excluded.hour, copy_to = excluded.copy_to, before_deploy = excluded.before_deploy",
    )
    .bind(cluster_id)
    .bind(&settings.schedule)
    .bind(settings.hour)
    .bind(&settings.copy_to)
    .bind(settings.before_deploy)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(map_err)?;
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/cluster/settings.rs"]
mod tests;
