//! Commands a person runs often on a server, kept under a name.

use crate::audit;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::runtime::SharedStreamRegistry;
use crate::server::service;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct SavedCommand {
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub command: String,
    /// Asks before it runs.
    pub confirm: bool,
}

#[derive(Debug, Deserialize)]
pub struct SaveCommand {
    /// Without one a new command is made.
    pub id: Option<String>,
    pub server_id: String,
    pub name: String,
    pub command: String,
    pub confirm: bool,
}

impl From<SavedCommand> for SaveCommand {
    fn from(saved: SavedCommand) -> Self {
        Self {
            id: Some(saved.id),
            server_id: saved.server_id,
            name: saved.name,
            command: saved.command,
            confirm: saved.confirm,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct CommandOutput {
    text: String,
    done: bool,
    /// Set when it ended by itself.
    status: Option<u32>,
    error: Option<String>,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS saved_commands (
            id TEXT PRIMARY KEY,
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            command TEXT NOT NULL,
            confirm INTEGER NOT NULL DEFAULT 0
        )
        "#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn save(pool: &DbPool, data: SaveCommand) -> Result<SavedCommand, String> {
    let saved = SavedCommand {
        id: data.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
        server_id: data.server_id,
        name: data.name.trim().to_string(),
        command: data.command.trim().to_string(),
        confirm: data.confirm,
    };
    if saved.name.is_empty() || saved.command.is_empty() {
        return Err("A saved command needs a name and a command".to_string());
    }
    sqlx::query(
        "INSERT INTO saved_commands (id, server_id, name, command, confirm) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, command = excluded.command, confirm = excluded.confirm",
    )
    .bind(&saved.id)
    .bind(&saved.server_id)
    .bind(&saved.name)
    .bind(&saved.command)
    .bind(saved.confirm)
    .execute(pool)
    .await
    .map_err(map_err)?;
    Ok(saved)
}

/// Of one server, or of all of them.
pub async fn list(pool: &DbPool, server_id: Option<&str>) -> Result<Vec<SavedCommand>, String> {
    sqlx::query_as::<_, SavedCommand>(
        "SELECT * FROM saved_commands WHERE ?1 IS NULL OR server_id = ?1 ORDER BY name COLLATE NOCASE",
    )
    .bind(server_id)
    .fetch_all(pool)
    .await
    .map_err(map_err)
}

#[tauri::command]
pub async fn list_saved_commands(pool: State<'_, DbPool>, server_id: Option<String>) -> CmdResult<Vec<SavedCommand>> {
    list(pool.inner(), server_id.as_deref()).await
}

#[tauri::command]
pub async fn save_command(pool: State<'_, DbPool>, data: SaveCommand) -> CmdResult<SavedCommand> {
    save(pool.inner(), data).await
}

#[tauri::command]
pub async fn delete_saved_command(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM saved_commands WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    Ok(())
}

/// Runs in the background; what it prints arrives as `command-output-<session_id>`.
/// `runtime_logs_stop` with the same id stops it.
#[tauri::command]
pub async fn run_saved_command(
    app: AppHandle,
    pool: State<'_, DbPool>,
    streams: State<'_, SharedStreamRegistry>,
    id: String,
    session_id: String,
) -> CmdResult<()> {
    let saved = sqlx::query_as::<_, SavedCommand>("SELECT * FROM saved_commands WHERE id = ?")
        .bind(&id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or("The command no longer exists")?;
    run(app, pool.inner(), streams.inner(), &saved.server_id, saved.name, saved.command, session_id).await
}

/// The same for a command that is not saved. Run on several servers, each has a session of its own.
#[tauri::command]
pub async fn run_command(
    app: AppHandle,
    pool: State<'_, DbPool>,
    streams: State<'_, SharedStreamRegistry>,
    server_id: String,
    command: String,
    session_id: String,
) -> CmdResult<()> {
    let command = command.trim().to_string();
    if command.is_empty() {
        return Err("Type a command".to_string());
    }
    run(app, pool.inner(), streams.inner(), &server_id, String::new(), command, session_id).await
}

async fn run(
    app: AppHandle,
    pool: &DbPool,
    streams: &SharedStreamRegistry,
    server_id: &str,
    name: String,
    command: String,
    session_id: String,
) -> Result<(), String> {
    let server = service::find(pool, server_id).await?;
    let pool = pool.clone();
    let streams = streams.clone();
    let cancel = streams.register(&session_id).await;
    tauri::async_runtime::spawn(async move {
        let event = format!("command-output-{session_id}");
        let send = |output: CommandOutput| {
            let _ = app.emit(&event, output);
        };
        let result = async {
            let session = service::ssh_session_long_lived(&server).await?;
            session
                .execute_streaming_until(
                    &command,
                    |text| send(CommandOutput { text, done: false, status: None, error: None }),
                    cancel.clone(),
                )
                .await
                .map_err(map_err)
        }
        .await;
        let stopped = cancel.is_cancelled();
        streams.stop(&session_id).await;
        let outcome = match &result {
            Err(e) => Err(e.clone()),
            Ok(_) if stopped => Err("Stopped".to_string()),
            Ok(Some(0)) => Ok(()),
            Ok(Some(status)) => Err(format!("Exit code {status}")),
            Ok(None) => Err("The connection ended before the command did".to_string()),
        };
        audit::record(&pool, "server", &server.id, "run-command", &name, Some(command), &outcome).await;
        send(CommandOutput {
            text: String::new(),
            done: true,
            status: result.ok().flatten(),
            error: outcome.err(),
        });
    });
    Ok(())
}
