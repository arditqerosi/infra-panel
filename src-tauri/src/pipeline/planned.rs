//! A cluster deploy at a chosen time, once, while the app runs. It starts as one by hand does, so
//! the lock, the image check and the backup before it still apply.

use super::commands::{begin, SharedPipelineRegistry, Start};
use super::versions::valid_version;
use crate::cluster::repository;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::deployment::planned::{due, future, Due, EVERY};
use crate::error::{map_err, CmdResult};
use crate::notify;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;
use std::collections::HashMap;
use tauri::{AppHandle, State};

#[derive(Debug, Clone, PartialEq, Serialize, FromRow)]
pub struct PlannedRun {
    pub cluster_id: String,
    pub version: String,
    /// `deploy` or `rollback`
    pub kind: String,
    pub at: String,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS planned_runs (
            cluster_id TEXT PRIMARY KEY REFERENCES clusters(id) ON DELETE CASCADE,
            version TEXT NOT NULL,
            kind TEXT NOT NULL,
            at TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn forget(pool: &DbPool, run: &PlannedRun) {
    // With its time: a new plan may have been made meanwhile.
    let _ = sqlx::query("DELETE FROM planned_runs WHERE cluster_id = ? AND at = ?").bind(&run.cluster_id).bind(&run.at).execute(pool).await;
}

pub async fn watch(app: AppHandle, pool: DbPool, clusters: SharedClusterManager, registry: SharedPipelineRegistry) {
    // Why a deploy could not start yet, for the message when its time has passed.
    let mut refused: HashMap<String, String> = HashMap::new();
    loop {
        tokio::time::sleep(EVERY).await;
        let planned: Vec<PlannedRun> = sqlx::query_as("SELECT * FROM planned_runs").fetch_all(&pool).await.unwrap_or_default();
        for run in planned {
            let Ok(time) = DateTime::parse_from_rfc3339(&run.at) else { continue };
            match due(time.with_timezone(&Utc), Utc::now()) {
                Due::Later => continue,
                Due::Now => {
                    let start = Start { version: run.version.clone(), kind: run.kind.clone(), ..Default::default() };
                    if let Err(e) = begin(&app, &pool, &clusters, &registry, &run.cluster_id, start).await {
                        // A backup or another deploy may be running: the next look tries again.
                        refused.insert(run.cluster_id.clone(), e);
                        continue;
                    }
                }
                Due::Missed => {
                    let why = refused.remove(&run.cluster_id).unwrap_or_else(|| "The app or the computer was not running at that time.".to_string());
                    let name = repository::find(&pool, &run.cluster_id).await.map_or_else(|_| "Cluster".to_string(), |c| c.name);
                    notify::send(&app, &format!("{name}: planned deploy did not run"), &why);
                }
            }
            refused.remove(&run.cluster_id);
            forget(&pool, &run).await;
        }
    }
}

#[tauri::command]
pub async fn planned_run(pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<Option<PlannedRun>> {
    sqlx::query_as("SELECT * FROM planned_runs WHERE cluster_id = ?").bind(&cluster_id).fetch_optional(pool.inner()).await.map_err(map_err)
}

async fn plan(pool: &DbPool, cluster_id: &str, version: &str, kind: &str, at: &str) -> Result<(), String> {
    valid_version(version)?;
    if !["deploy", "rollback"].contains(&kind) {
        return Err("Unknown run kind".to_string());
    }
    ensure_writable(&repository::find(pool, cluster_id).await?)?;
    sqlx::query("INSERT OR REPLACE INTO planned_runs (cluster_id, version, kind, at) VALUES (?, ?, ?, ?)")
        .bind(cluster_id)
        .bind(version)
        .bind(kind)
        .bind(future(at)?)
        .execute(pool)
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn plan_run(pool: State<'_, DbPool>, cluster_id: String, version: String, kind: String, at: String) -> CmdResult<()> {
    plan(pool.inner(), &cluster_id, &version, &kind, &at).await
}

#[tauri::command]
pub async fn cancel_planned_run(pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM planned_runs WHERE cluster_id = ?").bind(&cluster_id).execute(pool.inner()).await.map_err(map_err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::pipeline::executor::Executor;
    #[cfg(unix)]
    use crate::pipeline::preview::preview;

    #[tokio::test]
    async fn a_plan_is_replaced_and_only_for_the_future() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
        let later = (Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
        assert!(plan(&pool, "c", "v1", "deploy", "2020-01-01T00:00:00Z").await.is_err());
        assert!(plan(&pool, "c", "$(id)", "deploy", &later).await.is_err());
        assert!(plan(&pool, "c", "v1", "step", &later).await.is_err());
        plan(&pool, "c", "v1", "deploy", &later).await.unwrap();
        plan(&pool, "c", "v2", "rollback", &later).await.unwrap();
        let all: Vec<PlannedRun> = sqlx::query_as("SELECT * FROM planned_runs").fetch_all(&pool).await.unwrap();
        assert_eq!((all.len(), all[0].version.as_str()), (1, "v2"));
        forget(&pool, &PlannedRun { at: "another time".into(), ..all[0].clone() }).await;
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM planned_runs").fetch_one(&pool).await.unwrap(), 1);
        sqlx::query("UPDATE clusters SET read_only = 1").execute(&pool).await.unwrap();
        assert!(plan(&pool, "c", "v1", "deploy", &later).await.unwrap_err().contains("read-only"));
    }

    /// Only git and a folder of its own.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_preview_tells_what_a_version_brings_and_what_it_takes_back() {
        let folder = std::env::temp_dir().join(format!("preview {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let script = "git init -q -b main . && git config user.email t@example.com && git config user.name t && git config commit.gpgsign false
            echo 1 > a && git add . && git commit -qm one && git tag v1 && echo 2 > b && git add . && git commit -qm two && git tag v2 && git remote add origin \"$PWD\" && git checkout -q v1";
        let made = std::process::Command::new("sh").args(["-c", script]).current_dir(&folder).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let repo = folder.to_str().unwrap();
        let forward = preview(&Executor::Local, repo, "v2").await.unwrap();
        assert_eq!((forward.commits.len(), forward.commits[0].subject.as_str(), forward.files[0].path.as_str(), forward.dropped.len()), (1, "two", "b", 0));
        std::process::Command::new("git").args(["checkout", "-q", "v2"]).current_dir(&folder).output().unwrap();
        std::fs::write(folder.join("a"), "by hand").unwrap();
        let back = preview(&Executor::Local, repo, "v1").await.unwrap();
        assert_eq!((back.commits.len(), back.dropped.len(), back.overwritten.as_slice()), (0, 1, ["a".to_string()].as_slice()));
        assert!(preview(&Executor::Local, repo, "v9").await.is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
