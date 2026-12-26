//! From how much use on a server is worth a message.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use tauri::State;

const DISK_FULL: f64 = 90.0;

/// Percent; `None` = no message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct Limits {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { cpu: None, memory: None, disk: Some(DISK_FULL) }
    }
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS server_limits (
            server_id TEXT PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
            cpu REAL,
            memory REAL,
            disk REAL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn of(pool: &DbPool, server_id: &str) -> Limits {
    sqlx::query_as("SELECT cpu, memory, disk FROM server_limits WHERE server_id = ?")
        .bind(server_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub async fn save(pool: &DbPool, server_id: &str, limits: &Limits) -> Result<(), String> {
    if [limits.cpu, limits.memory, limits.disk].iter().flatten().any(|limit| !(1.0..=100.0).contains(limit)) {
        return Err("A limit is a percentage from 1 to 100".to_string());
    }
    sqlx::query("INSERT OR REPLACE INTO server_limits (server_id, cpu, memory, disk) VALUES (?, ?, ?, ?)")
        .bind(server_id)
        .bind(limits.cpu)
        .bind(limits.memory)
        .bind(limits.disk)
        .execute(pool)
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn server_limits(pool: State<'_, DbPool>, server_id: String) -> CmdResult<Limits> {
    Ok(of(pool.inner(), &server_id).await)
}

#[tauri::command]
pub async fn set_server_limits(pool: State<'_, DbPool>, server_id: String, limits: Limits) -> CmdResult<()> {
    save(pool.inner(), &server_id, &limits).await
}
