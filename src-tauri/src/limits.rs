//! From how much use on a server, or on a node of a cluster, is worth a message.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use tauri::State;

const DISK_FULL: f64 = 90.0;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    Server,
    Cluster,
}

impl Owner {
    fn name(self) -> &'static str {
        match self {
            Owner::Server => "server",
            Owner::Cluster => "cluster",
        }
    }
}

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
    for owner in [Owner::Server.name(), Owner::Cluster.name()] {
        sqlx::query(&format!(
            "CREATE TABLE IF NOT EXISTS {owner}_limits (
                {owner}_id TEXT PRIMARY KEY REFERENCES {owner}s(id) ON DELETE CASCADE,
                cpu REAL,
                memory REAL,
                disk REAL
            )"
        ))
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn of(pool: &DbPool, owner: Owner, id: &str) -> Limits {
    let owner = owner.name();
    sqlx::query_as(&format!("SELECT cpu, memory, disk FROM {owner}_limits WHERE {owner}_id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub async fn save(pool: &DbPool, owner: Owner, id: &str, limits: &Limits) -> Result<(), String> {
    if [limits.cpu, limits.memory, limits.disk].iter().flatten().any(|limit| !(1.0..=100.0).contains(limit)) {
        return Err("A limit is a percentage from 1 to 100".to_string());
    }
    let owner = owner.name();
    sqlx::query(&format!("INSERT OR REPLACE INTO {owner}_limits ({owner}_id, cpu, memory, disk) VALUES (?, ?, ?, ?)"))
        .bind(id)
        .bind(limits.cpu)
        .bind(limits.memory)
        .bind(limits.disk)
        .execute(pool)
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn get_limits(pool: State<'_, DbPool>, owner: Owner, id: String) -> CmdResult<Limits> {
    Ok(of(pool.inner(), owner, &id).await)
}

#[tauri::command]
pub async fn set_limits(pool: State<'_, DbPool>, owner: Owner, id: String, limits: Limits) -> CmdResult<()> {
    save(pool.inner(), owner, &id, &limits).await
}
