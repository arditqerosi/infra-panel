use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Pool, Sqlite};
use std::path::PathBuf;

pub type DbPool = Pool<Sqlite>;

pub async fn init_db(app_data_dir: PathBuf) -> Result<DbPool> {
    std::fs::create_dir_all(&app_data_dir)?;

    let db_path = app_data_dir.join("deployment.db");
    // Without secure_delete, a removed password stays readable in the file's free space.
    let options = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .pragma("secure_delete", "ON");

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    run_migrations(&pool).await?;

    Ok(pool)
}

/// Older versions moved credentials to the keychain but left them in the file's free space.
/// Rewrites the file without it, once. Call it after the credentials were moved.
pub async fn wipe_free_space(pool: &DbPool) -> Result<()> {
    let done: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(pool).await?;
    if done == 0 {
        sqlx::query("VACUUM").execute(pool).await?;
        sqlx::query("PRAGMA user_version = 1").execute(pool).await?;
    }
    Ok(())
}

pub(crate) async fn run_migrations(pool: &DbPool) -> Result<()> {
    crate::server::repository::migrate(pool).await?;
    crate::project::repository::migrate(pool).await?;
    crate::deployment::repository::migrate(pool).await?;
    crate::dns::repository::migrate(pool).await?;
    crate::cluster::repository::migrate(pool).await?;
    crate::cluster::setup::repository::migrate(pool).await?;
    crate::cluster::gone::migrate(pool).await?;
    crate::audit::migrate(pool).await?;
    crate::pipeline::repository::migrate(pool).await?;
    crate::git::migrate(pool).await?;
    crate::saved_commands::migrate(pool).await?;
    crate::expiry::migrate(pool).await?;
    crate::backup::schedule::migrate(pool).await?;
    crate::backup::cluster::migrate(pool).await?;
    crate::backup::state::migrate(pool).await?;
    crate::pipeline::planned::migrate(pool).await?;
    crate::k8s::history::migrate(pool).await?;
    crate::server::history::migrate(pool).await?;
    crate::server::container_history::migrate(pool).await?;
    crate::limits::migrate(pool).await?;
    crate::k8s::volumes::migrate(pool).await?;
    crate::k8s::outage::migrate(pool).await?;
    crate::server::sign_ins::migrate(pool).await?;
    crate::deployment::planned::migrate(pool).await?;
    crate::sites::migrate(pool).await?;
    crate::lock::migrate(pool).await?;
    crate::ci::watch::migrate(pool).await?;
    crate::charts::repository::migrate(pool).await?;
    crate::vpn::repository::migrate(pool).await?;
    crate::vpn::domain::repository::migrate(pool).await?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/db.rs"]
mod tests;
