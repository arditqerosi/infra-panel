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

pub async fn insert(pool: &DbPool, provider: &DnsProvider) -> Result<(), String> {
    sqlx::query("INSERT INTO dns_providers (id, name, provider, api_key, api_secret, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&provider.id)
        .bind(&provider.name)
        .bind(&provider.provider)
        .bind(&provider.api_key)
        .bind(&provider.api_secret)
        .bind(&provider.created_at)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn update(pool: &DbPool, provider: &DnsProvider) -> Result<(), String> {
    sqlx::query("UPDATE dns_providers SET name = ?, api_key = ?, api_secret = ? WHERE id = ?")
        .bind(&provider.name)
        .bind(&provider.api_key)
        .bind(&provider.api_secret)
        .bind(&provider.id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Without its credentials.
pub async fn row(id: &str, pool: &DbPool) -> Result<DnsProvider, String> {
    sqlx::query_as::<_, DnsProvider>("SELECT * FROM dns_providers WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|_| "DNS provider not found".to_string())
}

/// With its credentials.
pub async fn fetch_provider(id: &str, pool: &DbPool) -> Result<DnsProvider, String> {
    row(id, pool).await?.unlock()
}

/// Moves credentials that older versions kept in the database into the keychain.
pub async fn migrate_credentials(pool: &DbPool) {
    let providers = sqlx::query_as::<_, DnsProvider>("SELECT * FROM dns_providers WHERE api_secret <> ''")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    if providers.is_empty() {
        return;
    }
    for mut provider in providers {
        if provider.stash() {
            let _ = sqlx::query("UPDATE dns_providers SET api_key = '', api_secret = '' WHERE id = ?")
                .bind(&provider.id)
                .execute(pool)
                .await;
        }
    }
}
