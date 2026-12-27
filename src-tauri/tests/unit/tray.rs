use super::*;

#[test]
fn the_heading_counts_what_is_watched() {
    assert_eq!(all_fine(0, 0), "Nothing is watched");
    assert_eq!(all_fine(1, 0), "1 server, no problems");
    assert_eq!(all_fine(2, 1), "2 servers, 1 cluster, no problems");
}

#[tokio::test]
async fn recent_deploys_of_projects_and_clusters_are_mixed_by_time() {
    let pool = crate::live_tests::pool().await;
    crate::pipeline::repository::migrate(&pool).await.unwrap();
    for statement in [
        "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 'web', 'h', 'u', '')",
        "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's', 'shop', '/srv', '')",
        "INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'prod', 'kubeconfig', '')",
        "INSERT INTO deployments (id, project_id, status, started_at) VALUES ('1', 'p', 'success', '2026-01-01T10:00:00+00:00'), ('2', 'p', 'failed', '2026-01-03T10:00:00+00:00')",
        "INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at) VALUES ('3', 'c', 'abcdefabcdefabcdef', 'deploy', 'success', '2026-01-02T10:00:00+00:00')",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let rows = recent_deploys(&pool).await.unwrap();
    let ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, vec!["go:/servers/s", "go:/clusters/c/deploy", "go:/servers/s"]);
    assert!(rows[0].1.starts_with("shop: failed, 03 Jan"), "{}", rows[0].1);
    assert!(rows[1].1.starts_with("prod abcdefabcdef: success"), "{}", rows[1].1);
}
