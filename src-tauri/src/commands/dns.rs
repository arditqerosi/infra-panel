use crate::commands::{map_err, CmdResult};
use crate::db::DbPool;
use crate::dns::{DnsManager, DnsRecord, Domain};
use crate::models::{CreateDnsProvider, DnsProvider};
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

async fn fetch_provider(id: &str, pool: &DbPool) -> CmdResult<DnsProvider> {
    sqlx::query_as("SELECT * FROM dns_providers WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(|_| "DNS provider not found".to_string())
}

#[tauri::command]
pub async fn list_dns_providers(pool: State<'_, DbPool>) -> CmdResult<Vec<DnsProvider>> {
    sqlx::query_as("SELECT * FROM dns_providers ORDER BY created_at DESC")
        .fetch_all(&*pool)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn create_dns_provider(
    payload: CreateDnsProvider,
    pool: State<'_, DbPool>,
) -> CmdResult<DnsProvider> {
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO dns_providers (id, name, provider, api_key, api_secret, created_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&payload.name)
    .bind(&payload.provider)
    .bind(&payload.api_key)
    .bind(&payload.api_secret)
    .bind(&now)
    .execute(&*pool)
    .await
    .map_err(map_err)?;

    Ok(DnsProvider {
        id,
        name: payload.name,
        provider: payload.provider,
        api_key: payload.api_key,
        api_secret: payload.api_secret,
        created_at: now,
    })
}

#[tauri::command]
pub async fn delete_dns_provider(id: String, pool: State<'_, DbPool>) -> CmdResult<()> {
    sqlx::query("DELETE FROM dns_providers WHERE id = ?")
        .bind(&id)
        .execute(&*pool)
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn list_domains(provider_id: String, pool: State<'_, DbPool>) -> CmdResult<Vec<Domain>> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?.list_domains().await
}

#[tauri::command]
pub async fn list_dns_records(
    provider_id: String,
    domain: String,
    pool: State<'_, DbPool>,
) -> CmdResult<Vec<DnsRecord>> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?.list_records(&domain).await
}

#[tauri::command]
pub async fn add_dns_record(
    provider_id: String,
    domain: String,
    record: DnsRecord,
    pool: State<'_, DbPool>,
) -> CmdResult<()> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?.add_record(&domain, record).await
}

#[tauri::command]
pub async fn update_dns_record(
    provider_id: String,
    domain: String,
    record_type: String,
    name: String,
    record: DnsRecord,
    pool: State<'_, DbPool>,
) -> CmdResult<()> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?
        .update_record(&domain, &record_type, &name, record)
        .await
}

#[tauri::command]
pub async fn delete_dns_record(
    provider_id: String,
    domain: String,
    record_type: String,
    name: String,
    pool: State<'_, DbPool>,
) -> CmdResult<()> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?
        .delete_record(&domain, &record_type, &name)
        .await
}
