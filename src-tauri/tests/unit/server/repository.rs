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
