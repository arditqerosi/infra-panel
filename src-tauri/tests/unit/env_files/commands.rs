use super::*;

async fn pool_with(environment: &str, read_only: bool) -> DbPool {
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    sqlx::query("INSERT INTO clusters (id, name, access_kind, environment, read_only, profile_path, created_at) VALUES ('shop', 'Shop', 'kubeconfig', ?, ?, 'infra/panel.yaml', '')")
        .bind(environment)
        .bind(read_only)
        .execute(&pool)
        .await
        .unwrap();
    pool
}

async fn replace(pool: &DbPool, confirmed: &str) -> String {
    let change = Change { file: "app.env", name: "DB_PASSWORD", seen: "1", replace: true };
    set(pool, &Default::default(), &Default::default(), "shop", &change, Some("new-value"), confirmed).await.unwrap_err()
}

#[tokio::test]
async fn a_read_only_cluster_shows_and_changes_no_value() {
    let pool = pool_with("staging", true).await;
    assert!(show(&pool, "shop", "app.env", "DB_PASSWORD").await.unwrap_err().contains("read-only"));
    assert!(replace(&pool, "").await.contains("read-only"));
}

#[tokio::test]
async fn replacing_in_production_needs_the_name() {
    let pool = pool_with("production", false).await;
    assert!(replace(&pool, "").await.contains("Type DB_PASSWORD"));
    // Confirmed: it goes on to the next check.
    assert!(replace(&pool, "DB_PASSWORD").await.contains("no repository path"));
    let entries: Vec<(String, String, Option<String>)> = sqlx::query_as("SELECT action, target, error FROM audit_log").fetch_all(&pool).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!((entries[0].0.as_str(), entries[0].1.as_str()), ("secret replaced", "app.env DB_PASSWORD"));
    assert!(!format!("{entries:?}").contains("new-value"));
}
