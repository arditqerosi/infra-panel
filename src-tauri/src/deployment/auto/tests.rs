use super::*;

#[tokio::test]
async fn a_failed_commit_is_remembered_after_a_restart() {
    let pool = crate::live_tests::pool().await;
    for sql in [
        "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')",
        "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's', 'shop', '/srv', '')",
        "INSERT INTO deployments (id, project_id, status, commit_hash, started_at) VALUES ('1', 'p', 'failed', 'bad', ''), ('2', 'p', 'success', 'good', '')",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    assert!(failed_before(&pool, "p", "bad").await);
    assert!(!failed_before(&pool, "p", "good").await);
    assert!(!failed_before(&pool, "other", "bad").await);
}

#[test]
fn only_a_different_commit_is_new() {
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    assert_eq!(new_commit(&format!("{a}\n{b}\trefs/heads/main\n")), Some(b.clone()));
    assert_eq!(new_commit(&format!("{a}\n{a}\trefs/heads/main\n")), None);
    // The branch was deleted, or git asked for a password.
    assert_eq!(new_commit(&format!("{a}\n")), None);
    assert_eq!(new_commit("fatal: not a git repository\nx\n"), None);
}
