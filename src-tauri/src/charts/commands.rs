use super::model::{ChartVersion, SourceView};
use super::{repository, service};
use crate::db::DbPool;
use crate::error::CmdResult;
use tauri::State;

/// `look`: ask the sources now. Without it only those that were not asked for a day.
#[tauri::command]
pub async fn list_chart_sources(pool: State<'_, DbPool>, look: bool) -> CmdResult<Vec<SourceView>> {
    Ok(service::refresh(pool.inner(), look).await?.into_iter().map(service::view).collect())
}

#[tauri::command]
pub async fn add_chart_source(pool: State<'_, DbPool>, address: String, username: String, password: String) -> CmdResult<Vec<SourceView>> {
    service::add(pool.inner(), &address, &username, &password).await?;
    Ok(repository::list(pool.inner()).await?.into_iter().map(service::view).collect())
}

#[tauri::command]
pub async fn remove_chart_source(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    service::remove(pool.inner(), &id).await
}

#[tauri::command]
pub async fn list_chart_versions(pool: State<'_, DbPool>, address: String, chart: String) -> CmdResult<Vec<ChartVersion>> {
    Ok(service::chart(pool.inner(), &address, &chart).await?.versions)
}
