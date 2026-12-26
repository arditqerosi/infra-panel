use crate::db::DbPool;
use crate::dns::driver::{DnsRecord, Domain};
use crate::dns::model::{account, CreateDnsProvider, DnsProvider};
use crate::dns::repository::{self, fetch_provider};
use crate::dns::service::DnsManager;
use crate::error::{map_err, CmdResult};
use crate::secrets;
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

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
    let mut provider = DnsProvider {
        id: Uuid::new_v4().to_string(),
        name: payload.name,
        provider: payload.provider,
        api_key: payload.api_key.trim().to_string(),
        api_secret: payload.api_secret.trim().to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    // Refuses an unknown provider before anything is saved.
    DnsManager::driver(&provider)?;
    provider.stash();
    repository::insert(&pool, &provider).await?;
    Ok(provider)
}

#[tauri::command]
pub async fn delete_dns_provider(id: String, pool: State<'_, DbPool>) -> CmdResult<()> {
    sqlx::query("DELETE FROM dns_providers WHERE id = ?")
        .bind(&id)
        .execute(&*pool)
        .await
        .map_err(map_err)?;
    secrets::delete(&account(&id))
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
    original: DnsRecord,
    record: DnsRecord,
    pool: State<'_, DbPool>,
) -> CmdResult<()> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?
        .update_record(&domain, &original, record)
        .await
}

#[tauri::command]
pub async fn delete_dns_record(
    provider_id: String,
    domain: String,
    original: DnsRecord,
    pool: State<'_, DbPool>,
) -> CmdResult<()> {
    let provider = fetch_provider(&provider_id, &pool).await?;
    DnsManager::driver(&provider)?
        .delete_record(&domain, &original)
        .await
}
