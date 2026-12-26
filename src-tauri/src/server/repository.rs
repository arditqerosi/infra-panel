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

    sqlx::query("ALTER TABLE servers ADD COLUMN jump_server_id TEXT")
        .execute(pool)
        .await
        .ok();

    allow_no_key(pool).await
}

/// The first version required a key in every row. A server whose key is in the keychain, or that
/// uses a password, has none: such a table refuses new servers and keeps old keys in plain text.
///
/// The column is swapped and the table is not rebuilt: dropping the table deletes the projects.
async fn allow_no_key(pool: &DbPool) -> Result<()> {
    let required: bool = sqlx::query_scalar(r#"SELECT "notnull" FROM pragma_table_info('servers') WHERE name = 'ssh_key_encrypted'"#)
        .fetch_one(pool)
        .await?;
    if !required {
        return Ok(());
    }
    let mut change = pool.begin().await?;
    for sql in [
        "ALTER TABLE servers ADD COLUMN ssh_key_optional BLOB",
        "UPDATE servers SET ssh_key_optional = ssh_key_encrypted WHERE length(ssh_key_encrypted) > 0",
        "ALTER TABLE servers DROP COLUMN ssh_key_encrypted",
        "ALTER TABLE servers RENAME COLUMN ssh_key_optional TO ssh_key_encrypted",
    ] {
        sqlx::query(sql).execute(&mut *change).await?;
    }
    change.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_table_of_the_first_version_takes_servers_without_a_key() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        for sql in [
            "CREATE TABLE servers (id TEXT PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL, port INTEGER NOT NULL DEFAULT 22,
             username TEXT NOT NULL, ssh_key_encrypted BLOB NOT NULL, created_at TEXT NOT NULL)",
            "INSERT INTO servers VALUES ('k', 'k', 'h', 22, 'u', x'4142', ''), ('p', 'p', 'h', 22, 'u', x'', '')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        crate::project::repository::migrate(&pool).await.unwrap();
        sqlx::query("INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('x', 'k', 'x', '/', '')")
            .execute(&pool)
            .await
            .unwrap();

        for _ in 0..2 {
            crate::db::run_migrations(&pool).await.unwrap();
        }
        let servers: Vec<crate::server::model::Server> =
            sqlx::query_as("SELECT * FROM servers ORDER BY id").fetch_all(&pool).await.unwrap();
        assert_eq!(servers[0].ssh_key_encrypted.as_deref(), Some(&b"AB"[..]));
        assert_eq!(servers[1].ssh_key_encrypted, None);
        sqlx::query("UPDATE servers SET ssh_key_encrypted = NULL").execute(&pool).await.unwrap();
        let projects: i64 = sqlx::query_scalar("SELECT count(*) FROM projects").fetch_one(&pool).await.unwrap();
        assert_eq!(projects, 1);
    }
}
