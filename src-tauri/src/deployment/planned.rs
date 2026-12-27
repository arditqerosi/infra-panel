//! A deploy at a chosen time, once, while the app runs.

use crate::db::DbPool;
use crate::deployment::service::{self, DeployKind};
use crate::error::{map_err, CmdResult};
use crate::notify;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::FromRow;
use std::collections::HashMap;
use tauri::{AppHandle, State};

pub(crate) const EVERY: std::time::Duration = std::time::Duration::from_secs(20);
/// A night deploy must not run at ten in the morning because the computer slept.
const LATE_MINUTES: i64 = 15;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct PlannedDeploy {
    pub project_id: String,
    pub at: String,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS planned_deploys (
            project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
            at TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, PartialEq)]
pub(crate) enum Due {
    Later,
    Now,
    Missed,
}

pub(crate) fn due(at: DateTime<Utc>, now: DateTime<Utc>) -> Due {
    if now < at {
        Due::Later
    } else if now - at <= Duration::minutes(LATE_MINUTES) {
        Due::Now
    } else {
        Due::Missed
    }
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    // Why a deploy could not start yet, for the message when its time has passed.
    let mut refused: HashMap<String, String> = HashMap::new();
    loop {
        tokio::time::sleep(EVERY).await;
        let planned: Vec<(String, String, String)> =
            sqlx::query_as("SELECT d.project_id, d.at, p.name FROM planned_deploys d JOIN projects p ON p.id = d.project_id")
                .fetch_all(&pool)
                .await
                .unwrap_or_default();
        for (project_id, at, name) in planned {
            let Ok(time) = DateTime::parse_from_rfc3339(&at) else { continue };
            let done = match due(time.with_timezone(&Utc), Utc::now()) {
                Due::Later => false,
                Due::Now => match service::start(app.clone(), pool.clone(), &project_id, DeployKind::Planned).await {
                    Ok(_) => true,
                    // A backup may be running: the next look tries again.
                    Err(e) => {
                        refused.insert(project_id.clone(), e);
                        false
                    }
                },
                Due::Missed => {
                    let why = refused.remove(&project_id).unwrap_or_else(|| "The app or the computer was not running at that time.".to_string());
                    notify::send(&app, &format!("{name}: planned deploy did not run"), &why);
                    true
                }
            };
            if done {
                refused.remove(&project_id);
                // With its time: a new plan may have been made meanwhile.
                let _ = sqlx::query("DELETE FROM planned_deploys WHERE project_id = ? AND at = ?")
                    .bind(&project_id)
                    .bind(&at)
                    .execute(&pool)
                    .await;
            }
        }
    }
}

#[tauri::command]
pub async fn list_planned_deploys(pool: State<'_, DbPool>) -> CmdResult<Vec<PlannedDeploy>> {
    sqlx::query_as("SELECT * FROM planned_deploys").fetch_all(pool.inner()).await.map_err(map_err)
}

pub(crate) fn future(at: &str) -> Result<String, String> {
    let time = DateTime::parse_from_rfc3339(at).map_err(|_| "Not a time")?.with_timezone(&Utc);
    if time <= Utc::now() {
        return Err("Choose a time in the future".to_string());
    }
    Ok(time.to_rfc3339())
}

/// Without a time the plan is dropped.
#[tauri::command]
pub async fn plan_deploy(pool: State<'_, DbPool>, project_id: String, at: Option<String>) -> CmdResult<()> {
    let Some(at) = at else {
        sqlx::query("DELETE FROM planned_deploys WHERE project_id = ?")
            .bind(&project_id)
            .execute(pool.inner())
            .await
            .map_err(map_err)?;
        return Ok(());
    };
    sqlx::query("INSERT INTO planned_deploys (project_id, at) VALUES (?, ?) ON CONFLICT(project_id) DO UPDATE SET at = excluded.at")
        .bind(&project_id)
        .bind(future(&at)?)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_not_made_up_for_hours_later() {
        let at = Utc::now();
        assert_eq!(due(at, at - Duration::seconds(1)), Due::Later);
        assert_eq!(due(at, at + Duration::minutes(14)), Due::Now);
        assert_eq!(due(at, at + Duration::hours(7)), Due::Missed);
    }
}
