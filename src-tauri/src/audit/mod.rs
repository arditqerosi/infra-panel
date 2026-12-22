//! A local record of every action the panel takes on a server or cluster.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use tauri::State;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AuditEntry {
    pub id: String,
    pub at: String,
    /// `cluster` or `server`
    pub scope_kind: String,
    pub scope_id: String,
    pub action: String,
    pub target: String,
    pub detail: Option<String>,
    pub ok: bool,
    pub error: Option<String>,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS audit_log (
            id TEXT PRIMARY KEY,
            at TEXT NOT NULL,
            scope_kind TEXT NOT NULL,
            scope_id TEXT NOT NULL,
            action TEXT NOT NULL,
            target TEXT NOT NULL,
            detail TEXT,
            ok INTEGER NOT NULL,
            error TEXT
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_audit_scope_at ON audit_log(scope_id, at)")
        .execute(pool)
        .await?;
    Ok(())
}

/// Writes the row for an action that has already run. A failed write never fails the action.
pub async fn record<T>(
    pool: &DbPool,
    scope_kind: &str,
    scope_id: &str,
    action: &str,
    target: &str,
    detail: Option<String>,
    result: &Result<T, String>,
) {
    let _ = sqlx::query(
        "INSERT INTO audit_log (id, at, scope_kind, scope_id, action, target, detail, ok, error) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(Utc::now().to_rfc3339())
    .bind(scope_kind)
    .bind(scope_id)
    .bind(action)
    .bind(target)
    .bind(detail)
    .bind(result.is_ok())
    .bind(result.as_ref().err().cloned())
    .execute(pool)
    .await;
}

#[tauri::command]
pub async fn list_audit(
    pool: State<'_, DbPool>,
    scope_id: Option<String>,
    limit: Option<i64>,
) -> CmdResult<Vec<AuditEntry>> {
    let limit = limit.unwrap_or(200).clamp(1, 1000);
    match scope_id {
        Some(id) => sqlx::query_as::<_, AuditEntry>(
            "SELECT * FROM audit_log WHERE scope_id = ? ORDER BY at DESC LIMIT ?",
        )
        .bind(id)
        .bind(limit)
        .fetch_all(pool.inner())
        .await
        .map_err(map_err),
        None => sqlx::query_as::<_, AuditEntry>("SELECT * FROM audit_log ORDER BY at DESC LIMIT ?")
            .bind(limit)
            .fetch_all(pool.inner())
            .await
            .map_err(map_err),
    }
}
