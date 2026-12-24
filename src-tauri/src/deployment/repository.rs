use crate::db::DbPool;
use anyhow::Result;

pub async fn migrate(pool: &DbPool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS deployments (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            status TEXT NOT NULL,
            commit_hash TEXT,
            log TEXT,
            started_at TEXT NOT NULL,
            finished_at TEXT
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_deployments_project_id ON deployments(project_id)
        "#,
    )
    .execute(pool)
    .await?;

    // Fix corrupted FK from projects table migration
    let bad_fk: bool = sqlx::query_scalar::<_, String>(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='deployments'"
    )
    .fetch_one(pool)
    .await
    .map(|sql| sql.contains("projects_old"))
    .unwrap_or(false);

    if bad_fk {
        sqlx::query("ALTER TABLE deployments RENAME TO deployments_bad")
            .execute(pool)
            .await?;
        sqlx::query(
            r#"
            CREATE TABLE deployments (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                status TEXT NOT NULL,
                commit_hash TEXT,
                log TEXT,
                started_at TEXT NOT NULL,
                finished_at TEXT
            )
            "#,
        )
        .execute(pool)
        .await?;
        sqlx::query("INSERT INTO deployments SELECT * FROM deployments_bad")
            .execute(pool)
            .await?;
        sqlx::query("DROP TABLE deployments_bad")
            .execute(pool)
            .await?;
    }

    // Nothing can still be running when the app starts: a deploy left open was cut off.
    sqlx::query("UPDATE deployments SET status = 'failed', finished_at = ?, log = 'The app was closed while this ran' WHERE status IN ('running', 'pending')")
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(pool)
        .await?;

    Ok(())
}
