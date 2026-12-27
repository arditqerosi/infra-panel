//! Makes the backups of a project on a schedule, while the app runs. A time that passed while the
//! computer slept is made up for as soon as it is awake.

use super::commands::{copies_folder, copy, deploying, open, NO_DATABASE};
use super::service::{self, Backup, Busy, Database, Reason};
use crate::audit;
use crate::db::DbPool;
use crate::error::map_err;
use crate::notify;
use crate::project::model::Project;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDateTime, TimeZone, Utc};
use serde::Serialize;
use sqlx::FromRow;
use tauri::AppHandle;

pub(super) const EVERY: std::time::Duration = std::time::Duration::from_secs(60);

fn retry_after() -> Duration {
    Duration::minutes(30)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, FromRow)]
pub struct ScheduleState {
    /// Times before this one are not made up for: the schedule was set then.
    pub since: String,
    pub tried_at: Option<String>,
    pub done_at: Option<String>,
    /// Why the last try failed.
    pub error: Option<String>,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS backup_schedules (
            project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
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

pub fn check(schedule: Option<&str>, hour: i64) -> Result<(), String> {
    if !matches!(schedule, None | Some("daily" | "weekly")) || !(0..24).contains(&hour) {
        return Err("Not a backup schedule".to_string());
    }
    Ok(())
}

pub async fn state(pool: &DbPool, project_id: &str) -> Result<Option<ScheduleState>, String> {
    sqlx::query_as("SELECT since, tried_at, done_at, error FROM backup_schedules WHERE project_id = ?")
        .bind(project_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)
}

pub async fn start_from_now(pool: &DbPool, project_id: &str) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO backup_schedules (project_id, since) VALUES (?, ?)
         ON CONFLICT(project_id) DO UPDATE SET since = excluded.since, error = NULL",
    )
    .bind(project_id)
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(map_err)?;
    Ok(())
}

/// The newest time the schedule names that is not in the future.
fn last_slot(now: NaiveDateTime, schedule: &str, hour: i64) -> NaiveDateTime {
    let mut slot = now.date().and_hms_opt(hour as u32, 0, 0).unwrap_or(now);
    if slot > now {
        slot -= Duration::days(1);
    }
    if schedule == "weekly" {
        slot -= Duration::days(slot.weekday().num_days_from_monday().into());
    }
    slot
}

fn time(text: &Option<String>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text.as_deref()?).ok().map(|at| at.with_timezone(&Utc))
}

fn is_due(state: &ScheduleState, slot: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let since = time(&Some(state.since.clone())).unwrap_or(now);
    since < slot
        && time(&state.done_at).is_none_or(|at| at < slot)
        && time(&state.tried_at).is_none_or(|at| at < slot || now - at >= retry_after())
}

/// The time that a backup is due for now.
pub(super) fn due(state: &ScheduleState, schedule: &str, hour: i64) -> Option<DateTime<Utc>> {
    let slot = last_slot(Local::now().naive_local(), schedule, hour);
    // `None` is the hour that is skipped when summer time starts.
    let slot = Local.from_local_datetime(&slot).earliest()?.with_timezone(&Utc);
    is_due(state, slot, Utc::now()).then_some(slot)
}

/// A failure is told once per time, not at every new try.
pub(super) fn is_first_try(state: &ScheduleState, slot: DateTime<Utc>) -> bool {
    time(&state.tried_at).is_none_or(|at| at < slot)
}

pub(super) fn is_made(backups: &[Backup], database: &Database, slot: DateTime<Utc>) -> bool {
    backups.iter().any(|b| {
        b.reason == "schedule"
            && b.service == database.service
            && b.database == database.name
            && time(&Some(b.at.clone())).is_some_and(|at| at >= slot)
    })
}

/// Backs up each database that has no backup of this slot yet, so that a second try does not push
/// out older backups, and then copies.
async fn make(app: &AppHandle, pool: &DbPool, project_id: &str, slot: DateTime<Utc>) -> Result<(), String> {
    let (project, session) = open(pool, project_id).await?;
    let databases = service::databases(&session, &project).await?;
    if databases.is_empty() {
        return Err(NO_DATABASE.to_string());
    }
    let made = service::list(&session, project_id).await?;
    for database in &databases {
        if !is_made(&made, database, slot) {
            service::dump(&session, project_id, database, Reason::Schedule).await?;
            service::thin_out(&session, project_id, database, Reason::Schedule).await;
        }
    }
    copy(pool, &copies_folder(app), &session, &project).await
}

async fn run_if_due(app: &AppHandle, pool: &DbPool, project: &Project) -> Result<(), String> {
    let Some(schedule) = project.backup_schedule.as_deref() else { return Ok(()) };
    let Some(state) = state(pool, &project.id).await? else {
        // An imported project: its schedule starts here.
        return start_from_now(pool, &project.id).await;
    };
    let Some(slot) = due(&state, schedule, project.backup_hour) else { return Ok(()) };
    // Something else works on the databases: the next look tries again.
    let Ok(_busy) = Busy::start(&project.id) else { return Ok(()) };
    if deploying(pool, &project.id).await? {
        return Ok(());
    }

    let tried_at = Utc::now();
    let result = make(app, pool, &project.id, slot).await;
    audit::record(pool, "server", &project.server_id, "scheduled-backup", &project.name, None, &result).await;
    sqlx::query("UPDATE backup_schedules SET tried_at = ?1, error = ?2, done_at = CASE WHEN ?2 IS NULL THEN ?1 ELSE done_at END WHERE project_id = ?3")
        .bind(tried_at.to_rfc3339())
        .bind(result.as_ref().err())
        .bind(&project.id)
        .execute(pool)
        .await
        .map_err(map_err)?;
    if let (Err(e), true) = (&result, is_first_try(&state, slot)) {
        notify::send(app, &format!("{}: scheduled backup failed", project.name), e);
    }
    Ok(())
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    loop {
        tokio::time::sleep(EVERY).await;
        let projects = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE backup_schedule IS NOT NULL")
            .fetch_all(&pool)
            .await
            .unwrap_or_default();
        for project in projects {
            if let Err(e) = run_if_due(&app, &pool, &project).await {
                eprintln!("Scheduled backup of {}: {e}", project.name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn the_last_slot_is_never_in_the_future() {
        // 26 December 2026 is a Saturday.
        assert_eq!(last_slot(at("2026-12-26 03:00"), "daily", 3), at("2026-12-26 03:00"));
        assert_eq!(last_slot(at("2026-12-26 02:59"), "daily", 3), at("2026-12-25 03:00"));
        assert_eq!(last_slot(at("2026-12-26 12:00"), "weekly", 3), at("2026-12-21 03:00"));
        assert_eq!(last_slot(at("2026-12-21 02:00"), "weekly", 3), at("2026-12-14 03:00"));
        assert_eq!(last_slot(at("2026-12-21 04:00"), "weekly", 3), at("2026-12-21 03:00"));
    }

    #[test]
    fn a_slot_is_made_up_for_once_and_a_failure_is_tried_again() {
        let now = Utc::now();
        let slot = now - Duration::hours(5);
        let ago = |hours: i64| Some((now - Duration::hours(hours)).to_rfc3339());
        let state = |since, tried_at, done_at| ScheduleState { since: ago(since).unwrap(), tried_at, done_at, error: None };
        assert!(is_due(&state(48, None, None), slot, now));
        assert!(is_due(&state(48, ago(29), ago(29)), slot, now));
        // Set after the time had passed: it starts with the next one.
        assert!(!is_due(&state(1, None, None), slot, now));
        assert!(!is_due(&state(48, ago(4), ago(4)), slot, now));
        // Failed four hours ago, and just now.
        assert!(is_due(&state(48, ago(4), ago(29)), slot, now));
        assert!(!is_due(&state(48, ago(0), ago(29)), slot, now));
    }

    #[test]
    fn only_known_schedules_are_saved() {
        assert!(check(None, 3).is_ok() && check(Some("weekly"), 23).is_ok());
        assert!(check(Some("hourly"), 3).is_err() && check(Some("daily"), 24).is_err());
    }
}
