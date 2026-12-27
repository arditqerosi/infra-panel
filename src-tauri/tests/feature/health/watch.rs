use super::*;

/// PANEL_TEST_STOP is the container that serves the API of the test cluster. It is stopped and
/// started again, so it must be a cluster that nothing else uses.
#[tokio::test]
#[ignore]
async fn live_38_watches_a_cluster_that_goes_away_and_comes_back() {
    use crate::live_tests;
    use kube::api::{DeleteParams, PostParams};
    let Ok(container) = std::env::var("PANEL_TEST_STOP") else { return };
    let docker = |action: &str| {
        assert!(std::process::Command::new("docker").args([action, &container]).status().unwrap().success());
    };
    let pool = live_tests::pool().await;
    let cluster = live_tests::cluster();
    repository::save(&pool, &cluster).await.unwrap();
    let (clusters, watches) = (SharedClusterManager::default(), SharedWatchManager::default());
    let monitor = ClusterMonitor::default();
    let emitter: Emitter = Arc::new(crate::events::testing::Collector::default());
    let see = || look(&emitter, &pool, &clusters, &watches, &monitor, &cluster);
    let mut memory = Memory::default();

    let first = see().await.unwrap_or_else(|e| panic!("{}", e.text()));
    assert!(first.metrics.as_ref().is_some_and(|m| m.error.is_none() && !m.nodes.is_empty()), "measured at the first look");
    assert!(first.snapshot.nodes[0].ready && first.snapshot.nodes[0].pressure.is_empty());
    let low = Limits { cpu: None, memory: None, disk: Some(1.0) };
    assert!(memory.problems(&first, &low).values().any(|text| text.contains("Disk is")));

    let conn = clusters.connected(&cluster.id).await.unwrap();
    let jobs = kube::Api::<k8s_openapi::api::batch::v1::Job>::namespaced(conn.client.clone(), "default");
    let job = serde_norway::from_str(
        r#"
metadata: { name: watch-fails }
spec:
  backoffLimit: 0
  template:
    spec:
      restartPolicy: Never
      containers:
        - { name: main, image: "alpine:3", imagePullPolicy: IfNotPresent, command: [sh, -c, "echo cannot reach the database; exit 3"] }
"#,
    )
    .unwrap();
    jobs.create(&PostParams::default(), &job).await.unwrap();
    let mut told = None;
    for _ in 0..60 {
        let seen = see().await.unwrap_or_else(|e| panic!("{}", e.text()));
        if let Some(text) = memory.problems(&seen, &low).get("Job/default/watch-fails").cloned() {
            told = Some((text.clone(), job_log(&conn, &seen.snapshot, &text).await));
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    println!("{told:?}");
    jobs.delete("watch-fails", &DeleteParams::background()).await.unwrap();
    assert_eq!(told.unwrap().1.as_deref(), Some("cannot reach the database"));

    docker("stop");
    let gone = see().await.err().map(|e| e.text().to_string());
    println!("{gone:?}");
    docker("start");
    assert!(gone.is_some());
    assert_eq!(memory.missed("x"), None);
    assert!(memory.missed("x").is_some());
    let mut back = false;
    for _ in 0..40 {
        back = see().await.is_ok();
        if back {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(back, "it is seen again over the same connection");
    assert!(memory.answered().is_some());
}
