use super::*;

#[tokio::test]
async fn a_jump_server_is_never_a_circle() {
    let pool = crate::live_tests::pool().await;
    for (id, jump) in [("a", None), ("b", Some("a")), ("c", Some("b"))] {
        sqlx::query("INSERT INTO servers (id, name, host, username, jump_server_id, created_at) VALUES (?1, ?1, 'h', 'u', ?2, '')")
            .bind(id)
            .bind(jump)
            .execute(&pool)
            .await
            .unwrap();
    }
    assert!(check_jump(&pool, Some("a"), None).await.is_ok());
    assert!(check_jump(&pool, None, Some("c")).await.is_ok());
    assert!(check_jump(&pool, Some("c"), Some("a")).await.is_ok());
    assert!(check_jump(&pool, Some("a"), Some("a")).await.is_err());
    assert!(check_jump(&pool, Some("a"), Some("c")).await.is_err());
    assert!(check_jump(&pool, Some("a"), Some("gone")).await.is_err());
    assert_eq!(behind(&pool, "a").await.unwrap()[0].id, "b");
}
