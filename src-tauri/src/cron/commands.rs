use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::server::model::Server;
use crate::server::service::ssh_connect;
use tauri::State;

use super::model::{CreateCronJob, CronJob, UpdateCronJob};
use super::service;

#[tauri::command]
pub async fn list_cronjobs(pool: State<'_, DbPool>, server_id: String) -> CmdResult<Vec<CronJob>> {
    let server = fetch_server(&pool, &server_id).await?;
    let conn = ssh_connect(&server).await.map_err(map_err)?;
    service::list(&conn).await.map_err(map_err)
}

#[tauri::command]
pub async fn add_cronjob(
    pool: State<'_, DbPool>,
    server_id: String,
    data: CreateCronJob,
) -> CmdResult<Vec<CronJob>> {
    let server = fetch_server(&pool, &server_id).await?;
    let conn = ssh_connect(&server).await.map_err(map_err)?;
    service::add(&conn, &data.schedule, &data.command)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn update_cronjob(
    pool: State<'_, DbPool>,
    server_id: String,
    data: UpdateCronJob,
) -> CmdResult<Vec<CronJob>> {
    let server = fetch_server(&pool, &server_id).await?;
    let conn = ssh_connect(&server).await.map_err(map_err)?;
    service::update(&conn, data.id, &data.schedule, &data.command)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn delete_cronjob(
    pool: State<'_, DbPool>,
    server_id: String,
    id: usize,
) -> CmdResult<Vec<CronJob>> {
    let server = fetch_server(&pool, &server_id).await?;
    let conn = ssh_connect(&server).await.map_err(map_err)?;
    service::delete(&conn, id).await.map_err(map_err)
}

#[tauri::command]
pub async fn toggle_cronjob(
    pool: State<'_, DbPool>,
    server_id: String,
    id: usize,
) -> CmdResult<Vec<CronJob>> {
    let server = fetch_server(&pool, &server_id).await?;
    let conn = ssh_connect(&server).await.map_err(map_err)?;
    service::toggle(&conn, id).await.map_err(map_err)
}

async fn fetch_server(pool: &DbPool, server_id: &str) -> CmdResult<Server> {
    sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(server_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())
}
