use super::*;

#[test]
fn finds_the_base_images_in_the_log() {
    assert_eq!(base_image("#3 [internal] load metadata for docker.io/library/alpine:3.20"), Some("docker.io/library/alpine:3.20"));
    assert_eq!(base_image("#3 load metadata for --help"), None);
    assert_eq!(base_image("#5 [1/2] FROM docker.io/library/alpine:3.20"), None);
}

#[tokio::test]
async fn the_audit_log_gets_the_result() {
    let pool = crate::live_tests::pool().await;
    for sql in [
        "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')",
        "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's', 'shop', '/srv', '')",
        "INSERT INTO deployments (id, project_id, status, log, started_at) VALUES ('1', 'p', 'failed', 'one\ntwo', ''), ('2', 'p', 'success', 'x', '')",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let project: Project = sqlx::query_as("SELECT * FROM projects").fetch_one(&pool).await.unwrap();
    for id in ["1", "2", "gone"] {
        record(&pool, id, &project).await;
    }
    let rows: Vec<(String, String, bool, Option<String>)> =
        sqlx::query_as("SELECT action, target, ok, error FROM audit_log ORDER BY ok").fetch_all(&pool).await.unwrap();
    let row = |ok: bool, error: Option<&str>| ("rebuild".to_string(), "shop".to_string(), ok, error.map(str::to_string));
    assert_eq!(rows, [row(false, Some("two")), row(true, None)]);
}
