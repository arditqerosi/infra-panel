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
    /// The id of the finished cluster that these servers are added to. `nodes` then lists its
    /// members too.
    #[serde(default)]
    pub adds_to: Option<String>,
    /// The other way round: the servers of `adds_to` that are not `member` leave it.
    #[serde(default)]
    pub leaving: bool,
    /// They are dead: nothing is asked of them, and nothing is taken off them.
    #[serde(default)]
    pub gone: bool,
    /// JSON of the claims that get an empty volume once the server is gone.
    #[serde(skip)]
    pub lost_claims: String,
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
    /// It belonged to the cluster before this addition: nothing on it is ever taken away here.
    #[serde(default)]
    pub member: bool,
}

impl ClusterSetup {
    /// The cluster these servers belong to, as it is written on them.
    pub fn cluster_id(&self) -> &str {
        self.adds_to.as_deref().unwrap_or(&self.id)
    }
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
    sqlx::query("ALTER TABLE cluster_setups ADD COLUMN adds_to TEXT").execute(pool).await.ok();
    sqlx::query("ALTER TABLE cluster_setups ADD COLUMN leaving INTEGER NOT NULL DEFAULT 0").execute(pool).await.ok();
    sqlx::query("ALTER TABLE cluster_setups ADD COLUMN lost_claims TEXT NOT NULL DEFAULT ''").execute(pool).await.ok();
    sqlx::query("ALTER TABLE cluster_setups ADD COLUMN gone INTEGER NOT NULL DEFAULT 0").execute(pool).await.ok();
    sqlx::query("ALTER TABLE cluster_nodes ADD COLUMN member INTEGER NOT NULL DEFAULT 0").execute(pool).await.ok();
    // At the start of the app nothing runs yet.
    sqlx::query("UPDATE cluster_setups SET status = 'stopped', message = 'The app was closed in the middle of it. Nothing is broken: go on where it stopped.' WHERE status = 'running'")
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn save(pool: &DbPool, setup: &ClusterSetup) -> Result<(), String> {
    let mut change = pool.begin().await.map_err(map_err)?;
    sqlx::query(
        "INSERT INTO cluster_setups (id, name, environment, network, status, message, doing, log, created_at, adds_to, leaving, lost_claims, gone) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
    .bind(&setup.adds_to)
    .bind(setup.leaving)
    .bind(&setup.lost_claims)
    .bind(setup.gone)
    .execute(&mut *change)
    .await
    .map_err(map_err)?;
    for (position, node) in setup.nodes.iter().enumerate() {
        sqlx::query(
            "INSERT INTO cluster_nodes (cluster_id, server_id, position, name, role, address, state, detail, started, was_ready, member) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
        .bind(node.member)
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
    setup.nodes = sqlx::query_as("SELECT * FROM cluster_nodes WHERE cluster_id = ? ORDER BY role, position").bind(id).fetch_all(pool).await.map_err(map_err)?;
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

/// Whether servers are being added to this cluster, or removed from it.
pub async fn change_of(pool: &DbPool, cluster_id: &str) -> Result<Option<String>, String> {
    sqlx::query_scalar("SELECT id FROM cluster_setups WHERE adds_to = ?").bind(cluster_id).fetch_optional(pool).await.map_err(map_err)
}

/// The cluster made by this app that this server is a part of.
pub async fn cluster_with(pool: &DbPool, server_id: &str) -> Result<Option<String>, String> {
    sqlx::query_scalar("SELECT s.name FROM cluster_setups s JOIN cluster_nodes n ON n.cluster_id = s.id WHERE n.server_id = ? LIMIT 1")
        .bind(server_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)
}

/// The new servers become members, or those that left are no longer any, and the change is over:
/// both or neither.
pub async fn finish_change(pool: &DbPool, adding: &ClusterSetup) -> Result<(), String> {
    let cluster = adding.adds_to.as_deref().ok_or("The servers of this cluster are not being changed")?;
    let sql = if adding.leaving {
        "DELETE FROM cluster_nodes WHERE cluster_id = ?1 AND server_id IN (SELECT server_id FROM cluster_nodes WHERE cluster_id = ?2 AND member = 0)"
    } else {
        "INSERT INTO cluster_nodes (cluster_id, server_id, position, name, role, address, state, detail, started, was_ready)
         SELECT ?1, server_id, position, name, role, address, state, detail, started, was_ready FROM cluster_nodes WHERE cluster_id = ?2 AND member = 0"
    };
    let mut change = pool.begin().await.map_err(map_err)?;
    if adding.leaving {
        // The app and the deploys go on through the control server that is the first one now.
        sqlx::query(
            "UPDATE clusters SET server_id = (SELECT server_id FROM cluster_nodes WHERE cluster_id = ?2 AND member = 1 ORDER BY role, position LIMIT 1)
             WHERE (id = ?1 OR part_of = ?1) AND server_id IN (SELECT server_id FROM cluster_nodes WHERE cluster_id = ?2 AND member = 0)",
        )
        .bind(cluster)
        .bind(&adding.id)
        .execute(&mut *change)
        .await
        .map_err(map_err)?;
    }
    sqlx::query(sql).bind(cluster).bind(&adding.id).execute(&mut *change).await.map_err(map_err)?;
    sqlx::query("DELETE FROM cluster_nodes WHERE cluster_id = ?").bind(&adding.id).execute(&mut *change).await.map_err(map_err)?;
    sqlx::query("DELETE FROM cluster_setups WHERE id = ?").bind(&adding.id).execute(&mut *change).await.map_err(map_err)?;
    change.commit().await.map_err(map_err)
}

/// All control servers were lost, and this one took their place. The app goes through it now.
pub async fn replace_controls(pool: &DbPool, cluster_id: &str, new: &SetupNode) -> Result<(), String> {
    let mut change = pool.begin().await.map_err(map_err)?;
    sqlx::query("DELETE FROM cluster_nodes WHERE cluster_id = ? AND role = ?").bind(cluster_id).bind(Role::Control).execute(&mut *change).await.map_err(map_err)?;
    sqlx::query("INSERT INTO cluster_nodes (cluster_id, server_id, position, name, role, address, state, detail, started, was_ready) VALUES (?, ?, 0, ?, ?, ?, ?, '', 1, 1)")
        .bind(cluster_id)
        .bind(&new.server_id)
        .bind(&new.name)
        .bind(Role::Control)
        .bind(&new.address)
        .bind(NodeState::Ready)
        .execute(&mut *change)
        .await
        .map_err(map_err)?;
    sqlx::query("UPDATE clusters SET server_id = ?1 WHERE id = ?2 OR part_of = ?2").bind(&new.server_id).bind(cluster_id).execute(&mut *change).await.map_err(map_err)?;
    change.commit().await.map_err(map_err)
}

pub async fn delete(pool: &DbPool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM cluster_setups WHERE id = ?").bind(id).execute(pool).await.map(|_| ()).map_err(map_err)
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/repository.rs"]
mod tests;
