use anyhow::Result;
use sqlx::{sqlite::SqlitePoolOptions, Pool, Sqlite};
use std::path::PathBuf;

pub type DbPool = Pool<Sqlite>;

pub async fn init_db(app_data_dir: PathBuf) -> Result<DbPool> {
    std::fs::create_dir_all(&app_data_dir)?;

    let db_path = app_data_dir.join("deployment.db");
    let db_url = format!("sqlite:{}?mode=rwc", db_path.display());

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await?;

    run_migrations(&pool).await?;

    Ok(pool)
}

async fn run_migrations(pool: &DbPool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS servers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            host TEXT NOT NULL,
            port INTEGER NOT NULL DEFAULT 22,
            username TEXT NOT NULL,
            auth_type TEXT NOT NULL DEFAULT 'key',
            ssh_key_encrypted BLOB,
            password_encrypted BLOB,
            created_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

    // Migration: add auth_type column if missing (for existing DBs)
    sqlx::query("ALTER TABLE servers ADD COLUMN auth_type TEXT NOT NULL DEFAULT 'key'")
        .execute(pool)
        .await
        .ok();
    sqlx::query("ALTER TABLE servers ADD COLUMN password_encrypted BLOB")
        .execute(pool)
        .await
        .ok();

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS projects (
            id TEXT PRIMARY KEY,
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            repo_url TEXT NOT NULL,
            branch TEXT NOT NULL DEFAULT 'main',
            deploy_path TEXT NOT NULL,
            compose_file TEXT NOT NULL DEFAULT 'docker-compose.yml',
            pre_deploy TEXT,
            post_deploy TEXT,
            auto_deploy INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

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

    Ok(())
}
