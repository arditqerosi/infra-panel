use super::*;
use crate::runtime::model::{NodeInfo, NodeUsage, VolumeUsage};

fn seen(ready: bool, pressure: &[&str], disk: i64, errors: &[&str]) -> Seen {
    Seen {
        snapshot: Snapshot {
            nodes: vec![NodeInfo {
                name: "prod-1".into(),
                ready,
                pressure: pressure.iter().map(|p| p.to_string()).collect(),
                ..Default::default()
            }],
            errors: errors.iter().map(|e| e.to_string()).collect(),
            ..Default::default()
        },
        metrics: Some(MetricsSnapshot {
            nodes: vec![NodeUsage {
                name: "prod-1".into(),
                disk_used: Some(disk),
                disk_capacity: Some(100),
                ..Default::default()
            }],
            ..Default::default()
        }),
        alerts: None,
    }
}

#[test]
fn a_loss_is_told_once_and_so_is_the_return() {
    let mut memory = Memory::default();
    assert_eq!(memory.missed("x"), None, "a short loss");
    assert_eq!(memory.answered(), None);
    assert_eq!(memory.missed("x"), None);
    assert!(memory.missed("x").is_some_and(|text| text.contains("does not answer")));
    assert_eq!(memory.missed("x"), None);
    assert!(memory.answered().is_some());
    assert_eq!(memory.answered(), None);
}

#[test]
fn nodes_in_trouble_are_problems() {
    let mut memory = Memory::default();
    let mut texts = |seen| memory.problems(&seen, &Limits::default()).into_values().collect::<Vec<_>>();
    assert!(texts(seen(true, &[], 40, &[])).is_empty());
    assert_eq!(texts(seen(false, &[], 40, &[])), vec!["Node prod-1 is not ready"]);
    assert_eq!(texts(seen(true, &["disk"], 40, &[])), vec!["Node prod-1 is short of disk"]);
    assert_eq!(texts(seen(true, &[], 95, &[])), vec!["Node prod-1: Disk is 95% full"]);
    assert_eq!(texts(seen(true, &[], 88, &[])).len(), 1, "still near the limit");
    assert_eq!(texts(seen(true, &[], 40, &["pods: Unauthorized", "nodes: Unauthorized"])).len(), 1, "one message");
    assert!(texts(seen(true, &[], 40, &["nodes is forbidden: User"])).is_empty(), "a right that was not given");
}

#[test]
fn a_failed_measurement_does_not_clear_a_full_disk() {
    let mut memory = Memory::default();
    assert_eq!(memory.problems(&seen(true, &[], 95, &[]), &Limits::default()).len(), 1);
    let mut unmeasured = seen(true, &[], 40, &[]);
    unmeasured.metrics = Some(MetricsSnapshot { error: Some("timed out".into()), ..Default::default() });
    assert_eq!(memory.problems(&unmeasured, &Limits::default()).len(), 1);
    assert!(memory.problems(&seen(true, &[], 40, &[]), &Limits::default()).is_empty());
}

#[test]
fn a_full_volume_stays_told_while_its_pod_restarts() {
    let mut memory = Memory::default();
    let with = |used: Option<i64>| {
        let mut seen = seen(true, &[], 40, &[]);
        seen.metrics.as_mut().unwrap().volumes = used
            .map(|used| VolumeUsage { namespace: "shop".into(), claim: "data".into(), used, capacity: 100, on_node_disk: false })
            .into_iter()
            .collect();
        seen
    };
    let mut texts = |used: Option<i64>| memory.problems(&with(used), &Limits::default()).into_values().collect::<Vec<_>>();
    assert!(texts(Some(80)).is_empty());
    assert_eq!(texts(Some(95)), vec!["Volume shop/data is 95% full"]);
    assert_eq!(texts(None).len(), 1, "not measured");
    assert_eq!(texts(Some(88)).len(), 1, "near the limit");
    assert!(texts(Some(50)).is_empty());
    texts(Some(95));
    assert!((0..40).map(|_| texts(None).len()).last() == Some(0), "gone for good");
}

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
