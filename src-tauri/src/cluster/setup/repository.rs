use crate::cluster::setup::network::{Kind, Role};
use crate::db::DbPool;
use crate::error::map_err;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    Running,
    /// Failed, or stopped by the person. It can go on, or be taken back.
    Stopped,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum NodeState {
    Waiting,
    Working,
    Ready,
    Failed,
}

/// The making of a cluster. The cluster gets the same id once it runs.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ClusterSetup {
    pub id: String,
    pub name: String,
    pub environment: String,
    pub network: Kind,
    pub status: Status,
    /// Why it stopped.
    pub message: Option<String>,
    /// What it does now, about all servers together.
    pub doing: String,
    pub log: String,
    pub created_at: String,
    #[sqlx(skip)]
    pub nodes: Vec<SetupNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct SetupNode {
    pub server_id: String,
    pub name: String,
    pub role: Role,
    pub address: String,
    pub state: NodeState,
    pub detail: String,
    /// k3s was started on it by this installation.
    pub started: bool,
    /// It was a working part of the cluster: from then on nothing on it is deleted to try again.
    pub was_ready: bool,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS cluster_setups (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            environment TEXT NOT NULL,
            network TEXT NOT NULL,
            status TEXT NOT NULL,
            message TEXT,
            doing TEXT NOT NULL DEFAULT '',
            log TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        )"#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS cluster_nodes (
            cluster_id TEXT NOT NULL REFERENCES cluster_setups(id) ON DELETE CASCADE,
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            name TEXT NOT NULL,
            role TEXT NOT NULL,
            address TEXT NOT NULL,
            state TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '',
            started INTEGER NOT NULL DEFAULT 0,
            was_ready INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (cluster_id, server_id)
        )"#,
    )
    .execute(pool)
    .await?;
    // At the start of the app nothing runs yet.
    sqlx::query("UPDATE cluster_setups SET status = 'stopped', message = 'The app was closed while the cluster was being created. Nothing is broken: go on where it stopped.' WHERE status = 'running'")
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn save(pool: &DbPool, setup: &ClusterSetup) -> Result<(), String> {
    let mut change = pool.begin().await.map_err(map_err)?;
    sqlx::query(
        "INSERT INTO cluster_setups (id, name, environment, network, status, message, doing, log, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET status = excluded.status, message = excluded.message, doing = excluded.doing, log = excluded.log",
    )
    .bind(&setup.id)
    .bind(&setup.name)
    .bind(&setup.environment)
    .bind(setup.network)
    .bind(setup.status)
    .bind(&setup.message)
    .bind(&setup.doing)
    .bind(&setup.log)
    .bind(&setup.created_at)
    .execute(&mut *change)
    .await
    .map_err(map_err)?;
    for (position, node) in setup.nodes.iter().enumerate() {
        sqlx::query(
            "INSERT INTO cluster_nodes (cluster_id, server_id, position, name, role, address, state, detail, started, was_ready) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(cluster_id, server_id) DO UPDATE SET state = excluded.state, detail = excluded.detail, started = excluded.started, was_ready = excluded.was_ready",
        )
        .bind(&setup.id)
        .bind(&node.server_id)
        .bind(position as i64)
        .bind(&node.name)
        .bind(node.role)
        .bind(&node.address)
        .bind(node.state)
        .bind(&node.detail)
        .bind(node.started)
        .bind(node.was_ready)
        .execute(&mut *change)
        .await
        .map_err(map_err)?;
    }
    change.commit().await.map_err(map_err)
}

pub async fn find(pool: &DbPool, id: &str) -> Result<Option<ClusterSetup>, String> {
    let Some(mut setup) = sqlx::query_as::<_, ClusterSetup>("SELECT * FROM cluster_setups WHERE id = ?").bind(id).fetch_optional(pool).await.map_err(map_err)? else {
        return Ok(None);
    };
    setup.nodes = sqlx::query_as("SELECT * FROM cluster_nodes WHERE cluster_id = ? ORDER BY position").bind(id).fetch_all(pool).await.map_err(map_err)?;
    Ok(Some(setup))
}

/// Those that did not become a cluster yet.
pub async fn unfinished(pool: &DbPool) -> Result<Vec<ClusterSetup>, String> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM cluster_setups WHERE status <> 'done' ORDER BY created_at").fetch_all(pool).await.map_err(map_err)?;
    let mut setups = Vec::new();
    for id in ids {
        setups.extend(find(pool, &id).await?);
    }
    Ok(setups)
}

/// The unfinished cluster this server is a part of.
pub async fn unfinished_with(pool: &DbPool, server_id: &str) -> Result<Option<String>, String> {
    sqlx::query_scalar("SELECT s.name FROM cluster_setups s JOIN cluster_nodes n ON n.cluster_id = s.id WHERE n.server_id = ? AND s.status <> 'done'")
        .bind(server_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)
}

pub async fn delete(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM cluster_setups WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/repository.rs"]
mod tests;
