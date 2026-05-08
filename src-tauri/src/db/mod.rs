mod deployments;
mod dns;
mod projects;
mod servers;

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
    servers::migrate(pool).await?;
    projects::migrate(pool).await?;
    deployments::migrate(pool).await?;
    dns::migrate(pool).await?;
    Ok(())
}
