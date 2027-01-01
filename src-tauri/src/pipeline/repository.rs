use crate::db::DbPool;
use crate::pipeline::model::{PipelineRun, PipelineStep, RunDetail, RunPage};
use anyhow::Result;
use sqlx::SqliteConnection;

/// The steps the app adds itself: the backup of the databases, and the checkout.
pub(super) const BACKUP_STEP: &str = "panel-backup";
pub(super) const OWN_STEPS: [&str; 2] = [BACKUP_STEP, "checkout"];

pub async fn migrate(pool: &DbPool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS pipeline_runs (
            id TEXT PRIMARY KEY,
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            version TEXT NOT NULL,
            kind TEXT NOT NULL,
            status TEXT NOT NULL,
            started_at TEXT NOT NULL,
            finished_at TEXT,
            error TEXT
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_pipeline_runs_cluster ON pipeline_runs(cluster_id, started_at)")
        .execute(pool)
        .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS pipeline_steps (
            run_id TEXT NOT NULL REFERENCES pipeline_runs(id) ON DELETE CASCADE,
            step_id TEXT NOT NULL,
            position INTEGER NOT NULL,
            name TEXT NOT NULL,
            status TEXT NOT NULL,
            started_at TEXT,
            finished_at TEXT,
            log TEXT,
            PRIMARY KEY (run_id, step_id)
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Where a run went, so that it is not continued somewhere else. Missing for older runs.
    sqlx::query("ALTER TABLE pipeline_runs ADD COLUMN target TEXT").execute(pool).await.ok();

    // Nothing can still be running when the app starts: a run left open was cut off.
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query("UPDATE pipeline_steps SET status = 'failed', finished_at = ? WHERE status = 'running'")
        .bind(&now)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE pipeline_steps SET status = 'skipped' WHERE status = 'pending' AND run_id IN (SELECT id FROM pipeline_runs WHERE status = 'running')")
        .execute(pool)
        .await?;
    sqlx::query("UPDATE pipeline_runs SET status = 'failed', finished_at = ?, error = 'The app was closed while this ran' WHERE status = 'running'")
        .bind(&now)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list(pool: &DbPool, cluster_id: &str, limit: i64, offset: i64, search: &str) -> Result<RunPage, String> {
    // Empty search = `%%`, which matches every row.
    let like = format!("%{}%", search.trim());
    const MATCH: &str = "cluster_id = ? AND (version LIKE ? OR kind LIKE ? OR status LIKE ? OR IFNULL(error, '') LIKE ?)";
    let runs = sqlx::query_as::<_, PipelineRun>(&format!(
        "SELECT * FROM pipeline_runs WHERE {MATCH} ORDER BY started_at DESC LIMIT ? OFFSET ?"
    ))
    .bind(cluster_id)
    .bind(&like)
    .bind(&like)
    .bind(&like)
    .bind(&like)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM pipeline_runs WHERE {MATCH}"))
        .bind(cluster_id)
        .bind(&like)
        .bind(&like)
        .bind(&like)
        .bind(&like)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(RunPage { runs, total })
}

/// Where a run that did not get to its end can go on: at its first step that is not done. Not at
/// those the app adds itself, and not without any step done: that is a deploy from the start.
fn first_open<'a>(run: &PipelineRun, steps: &'a [PipelineStep]) -> Option<&'a PipelineStep> {
    if run.kind == "step" || !["failed", "stopped"].contains(&run.status.as_str()) {
        return None;
    }
    let open = steps.iter().position(|step| step.status != "success").filter(|i| *i > 0)?;
    Some(&steps[open]).filter(|step| !OWN_STEPS.contains(&step.step_id.as_str()))
}

/// Puts the steps of `old_run` before `position` into `run`, as they ended there.
pub async fn keep_done(connection: &mut SqliteConnection, run: &str, old_run: &str, position: i64) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO pipeline_steps (run_id, step_id, position, name, status, started_at, finished_at, log)
         SELECT ?1, step_id, position, name, status, started_at, finished_at,
                CASE WHEN log LIKE ?2 || '%' THEN log ELSE ?2 || char(10) || IFNULL(log, '') END
         FROM pipeline_steps WHERE run_id = ?3 AND position < ?4",
    )
    .bind(run)
    .bind("Done in an earlier run, not repeated.")
    .bind(old_run)
    .bind(position)
    .execute(connection)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn target(pool: &DbPool, run_id: &str) -> Result<Option<String>, String> {
    sqlx::query_scalar("SELECT target FROM pipeline_runs WHERE id = ?").bind(run_id).fetch_one(pool).await.map_err(|e| e.to_string())
}

pub async fn detail(pool: &DbPool, run_id: &str) -> Result<RunDetail, String> {
    let run = sqlx::query_as::<_, PipelineRun>("SELECT * FROM pipeline_runs WHERE id = ?")
        .bind(run_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Run not found")?;
    let steps = sqlx::query_as::<_, PipelineStep>(
        "SELECT * FROM pipeline_steps WHERE run_id = ? ORDER BY position",
    )
    .bind(run_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    // An older run must not go on over a newer one, and it must be known where it went.
    let newest: Option<(String, Option<String>)> = sqlx::query_as("SELECT id, target FROM pipeline_runs WHERE cluster_id = ? AND kind != 'step' ORDER BY started_at DESC LIMIT 1")
        .bind(&run.cluster_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    let continue_from = first_open(&run, &steps).filter(|_| newest.is_some_and(|(id, target)| id == run.id && target.is_some())).map(|step| step.step_id.clone());
    Ok(RunDetail { run, steps, continue_from })
}

#[cfg(test)]
#[path = "../../tests/unit/pipeline/repository.rs"]
mod tests;
