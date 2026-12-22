use crate::db::DbPool;
use crate::pipeline::model::{PipelineRun, PipelineStep, RunDetail, RunPage};
use anyhow::Result;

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
    Ok(RunDetail { run, steps })
}
