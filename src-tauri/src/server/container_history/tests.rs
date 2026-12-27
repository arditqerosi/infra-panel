use super::*;

#[tokio::test]
async fn every_container_has_its_own_line() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
    let usage = |name: &str| InstanceUsage { name: name.into(), cpu_m: 1500, mem_bytes: 64, ..Default::default() };
    record(&pool, "s", &[usage("web"), usage("db")]).await;
    let found = read(&pool, "s", 60, Utc::now().timestamp()).await.unwrap();
    assert_eq!(found.cpu.iter().map(|s| s.labels["name"].as_str()).collect::<Vec<_>>(), vec!["db", "web"]);
    assert_eq!((found.cpu[0].points[0].1, found.memory[1].points[0].1), (150.0, 64.0));
}
