//! What the person looked at and decided to leave as it is, with the reason.

use crate::db::DbPool;
use crate::error::map_err;
use std::collections::HashMap;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS cluster_outage_aside (
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            key TEXT NOT NULL,
            reason TEXT NOT NULL,
            PRIMARY KEY (cluster_id, key)
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn all(pool: &DbPool, cluster_id: &str) -> Result<HashMap<String, String>, String> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, reason FROM cluster_outage_aside WHERE cluster_id = ?").bind(cluster_id).fetch_all(pool).await.map_err(map_err)?;
    Ok(rows.into_iter().collect())
}

/// Without a reason it counts again.
pub async fn set(pool: &DbPool, cluster_id: &str, key: &str, reason: Option<&str>) -> Result<(), String> {
    let done = match reason {
        Some(reason) => {
            if reason.trim().is_empty() {
                return Err("Say why it can stay like this.".to_string());
            }
            sqlx::query("INSERT INTO cluster_outage_aside (cluster_id, key, reason) VALUES (?, ?, ?) ON CONFLICT(cluster_id, key) DO UPDATE SET reason = excluded.reason")
                .bind(cluster_id)
                .bind(key)
                .bind(reason.trim())
                .execute(pool)
                .await
        }
        None => sqlx::query("DELETE FROM cluster_outage_aside WHERE cluster_id = ? AND key = ?").bind(cluster_id).bind(key).execute(pool).await,
    };
    done.map(|_| ()).map_err(map_err)
}
