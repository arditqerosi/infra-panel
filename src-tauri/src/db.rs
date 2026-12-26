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
    crate::server::repository::migrate(pool).await?;
    crate::project::repository::migrate(pool).await?;
    crate::deployment::repository::migrate(pool).await?;
    crate::dns::repository::migrate(pool).await?;
    crate::cluster::repository::migrate(pool).await?;
    crate::audit::migrate(pool).await?;
    crate::pipeline::repository::migrate(pool).await?;
    crate::git::migrate(pool).await?;
    crate::saved_commands::migrate(pool).await?;
    crate::expiry::migrate(pool).await?;
    Ok(())
}
