use crate::db::DbPool;
use crate::dns::model::DnsProvider;
use anyhow::Result;

pub async fn migrate(pool: &DbPool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS dns_providers (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            provider TEXT NOT NULL DEFAULT 'godaddy',
            api_key TEXT NOT NULL,
            api_secret TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn fetch_provider(id: &str, pool: &DbPool) -> Result<DnsProvider, String> {
    sqlx::query_as("SELECT * FROM dns_providers WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|_| "DNS provider not found".to_string())
}
