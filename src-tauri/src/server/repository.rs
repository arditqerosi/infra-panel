use crate::db::DbPool;
use anyhow::Result;

pub async fn migrate(pool: &DbPool) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS servers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            host TEXT NOT NULL,
            port INTEGER NOT NULL DEFAULT 22,
            username TEXT NOT NULL,
            auth_type TEXT NOT NULL DEFAULT 'key',
            ssh_key_encrypted BLOB,
            password_encrypted BLOB,
            created_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query("ALTER TABLE servers ADD COLUMN auth_type TEXT NOT NULL DEFAULT 'key'")
        .execute(pool)
        .await
        .ok();

    sqlx::query("ALTER TABLE servers ADD COLUMN password_encrypted BLOB")
        .execute(pool)
        .await
        .ok();

    sqlx::query("ALTER TABLE servers ADD COLUMN monitored INTEGER NOT NULL DEFAULT 1")
        .execute(pool)
        .await
        .ok();

    Ok(())
}
