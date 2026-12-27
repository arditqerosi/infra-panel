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

/// What the form sends: every field, also the empty ones.
fn new_server(auth_type: &str, key: &str, password: &str) -> CreateServer {
    serde_json::from_value(serde_json::json!({
        "name": "web", "host": "192.0.2.1", "port": 22, "username": "root", "auth_type": auth_type,
        "ssh_private_key": key, "key_passphrase": "", "password": password, "jump_server_id": "",
    }))
    .unwrap()
}

#[test]
fn a_server_with_a_password_needs_no_key() {
    assert_eq!(credentials(&new_server("password", "", "secret")).unwrap(), (None, Some(b"secret".to_vec())));
    assert!(credentials(&new_server("password", "", "")).unwrap_err().starts_with("Password is required"));
    assert!(credentials(&new_server("key", "", "")).unwrap_err().starts_with("SSH private key is required"));
    assert!(credentials(&new_server("key", "not a key", "")).unwrap_err().starts_with("Invalid SSH key"));
}
