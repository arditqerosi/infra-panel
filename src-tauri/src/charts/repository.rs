use super::model::{Chart, ChartSource};
use crate::db::DbPool;
use crate::error::map_err;
use chrono::Utc;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS chart_sources (
            id TEXT PRIMARY KEY NOT NULL,
            address TEXT NOT NULL UNIQUE,
            username TEXT,
            found TEXT NOT NULL DEFAULT '[]',
            looked_at TEXT,
            tried_at TEXT,
            error TEXT
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list(pool: &DbPool) -> Result<Vec<ChartSource>, String> {
    sqlx::query_as("SELECT * FROM chart_sources ORDER BY address").fetch_all(pool).await.map_err(map_err)
}

pub async fn find(pool: &DbPool, address: &str) -> Result<Option<ChartSource>, String> {
    sqlx::query_as("SELECT * FROM chart_sources WHERE address = ?").bind(address).fetch_optional(pool).await.map_err(map_err)
}

pub async fn insert(pool: &DbPool, id: &str, address: &str, username: Option<&str>) -> Result<(), String> {
    sqlx::query("INSERT INTO chart_sources (id, address, username) VALUES (?, ?, ?)")
        .bind(id)
        .bind(address)
        .bind(username)
        .execute(pool)
        .await
        .map_err(map_err)?;
    Ok(())
}

pub async fn delete(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM chart_sources WHERE id = ?").bind(id).execute(pool).await.map_err(map_err)?;
    Ok(())
}

/// A look that failed keeps what was found before.
pub async fn looked(pool: &DbPool, id: &str, found: &Result<Vec<Chart>, String>) -> Result<(), String> {
    let now = Utc::now().to_rfc3339();
    let query = match found {
        Ok(charts) => sqlx::query("UPDATE chart_sources SET found = ?, looked_at = ?, tried_at = ?, error = NULL WHERE id = ?")
            .bind(serde_json::to_string(charts).map_err(map_err)?)
            .bind(now.clone())
            .bind(now)
            .bind(id),
        Err(error) => sqlx::query("UPDATE chart_sources SET tried_at = ?, error = ? WHERE id = ?").bind(now).bind(error.clone()).bind(id),
    };
    query.execute(pool).await.map_err(map_err)?;
    Ok(())
}
