use super::*;
use crate::runtime::model::{InstanceUsage, NodeUsage};

#[tokio::test]
async fn the_pods_of_a_workload_are_one_line_and_a_growing_disk_is_told() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
    let pod = |name: &str| InstanceUsage { namespace: "shop".into(), name: name.into(), workload_id: Some("Deployment/shop/web".into()), cpu_m: 250, mem_bytes: 10, ..Default::default() };
    let node = NodeUsage { name: "n1".into(), cpu_m: Some(1000), cpu_capacity_m: Some(4000), ..Default::default() };
    let metrics = MetricsSnapshot { instances: vec![pod("web-a"), pod("web-b")], nodes: vec![node], ..Default::default() };
    record(&pool, "c", &metrics).await;
    // A second look in the same five minutes adds nothing.
    record(&pool, "c", &MetricsSnapshot { instances: vec![pod("web-a")], ..metrics.clone() }).await;
    let found = read(&pool, "c", 60).await.unwrap();
    assert_eq!((found.workload_cpu.len(), found.workload_cpu[0].labels["name"].as_str(), found.workload_cpu[0].points[0].1), (1, "shop/web", 0.5));
    assert_eq!((found.workload_memory[0].points[0].1, found.node_cpu[0].points[0].1), (20.0, 25.0));
    assert!(found.node_disk.is_empty() && found.disk_full.is_empty());

    let now = Utc::now().timestamp() / HOUR * HOUR;
    for hour in 0..72 {
        sqlx::query("INSERT INTO node_metrics (cluster_id, at, name, disk) VALUES ('c', ?, 'n2', ?)").bind(now - hour * HOUR).bind(80.0 - hour as f64 * 0.1).execute(&pool).await.unwrap();
    }
    let days = read(&pool, "c", 60).await.unwrap().disk_full["n2"];
    assert!((7.0..10.0).contains(&days), "{days}");
}
