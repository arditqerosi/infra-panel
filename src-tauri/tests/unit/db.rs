use super::*;

#[tokio::test]
async fn removed_credentials_do_not_stay_in_the_file() {
    let dir = std::env::temp_dir().join(format!("db-wipe-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("deployment.db");
    let holds = |text: &str| {
        let bytes = std::fs::read(&file).unwrap();
        bytes.windows(text.len()).any(|part| part == text.as_bytes())
    };

    // As an older version left it: cleared, but still in the file.
    let old = SqlitePoolOptions::new()
        .connect_with(SqliteConnectOptions::new().filename(&file).create_if_missing(true).pragma("secure_delete", "OFF"))
        .await
        .unwrap();
    // As long as a key, so that it has pages of its own.
    let insert = "INSERT INTO t VALUES (printf('%20000s', 'OLD-SECRET'))";
    for sql in ["CREATE TABLE t (v BLOB)", insert, "UPDATE t SET v = NULL"] {
        sqlx::query(sql).execute(&old).await.unwrap();
    }
    old.close().await;
    assert!(holds("OLD-SECRET"));

    let pool = init_db(dir.clone()).await.unwrap();
    wipe_free_space(&pool).await.unwrap();
    assert!(!holds("OLD-SECRET"));

    sqlx::query("INSERT INTO t VALUES ('NEW-SECRET')").execute(&pool).await.unwrap();
    assert!(holds("NEW-SECRET"));
    sqlx::query("DELETE FROM t").execute(&pool).await.unwrap();
    assert!(!holds("NEW-SECRET"));
    pool.close().await;
    // Windows can hold the file for a moment after the pool is closed.
    let _ = std::fs::remove_dir_all(dir);
}
