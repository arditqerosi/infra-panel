//! Reads of whatever runs in the cluster, and the ways to reach it.

use super::*;

#[tokio::test]
#[ignore]
async fn live_01_connects_and_lists_workloads() {
    let conn = conn().await;
    assert!(conn.api_url.contains("127.0.0.1"), "0.0.0.0 must be rewritten: {}", conn.api_url);

    let runtime = KubeRuntime {
        client: conn.client.clone(),
        namespaces: None,
    };
    let snapshot = runtime.workloads().await.unwrap();
    assert!(snapshot.errors.is_empty(), "{:?}", snapshot.errors);
    assert!(!snapshot.nodes.is_empty());
    assert!(snapshot.nodes[0].ready);
    let with_pods = snapshot
        .workloads
        .iter()
        .find(|w| w.kind == "Deployment" && !w.instances.is_empty())
        .expect("a Deployment with pods");
    assert!(with_pods.instances[0].containers[0].image.len() > 3);
    println!(
        "{} workloads, {} nodes, {} events; e.g. {} = {} ({}/{})",
        snapshot.workloads.len(),
        snapshot.nodes.len(),
        snapshot.events.len(),
        with_pods.id,
        with_pods.status,
        with_pods.ready,
        with_pods.desired
    );
}

#[tokio::test]
#[ignore]
async fn live_02_watch_sends_snapshots_and_metrics() {
    let conn = conn().await;
    let collector = Arc::new(Collector::default());
    let emitter: Emitter = collector.clone();
    let manager = WatchManager::default();
    let handle = manager.ensure(conn.clone(), emitter).await;

    let first = handle.snapshot();
    assert!(!first.workloads.is_empty(), "the first snapshot must already hold workloads");

    until("a metrics event", || async { !collector.named("metrics:live").is_empty() }).await;
    let metrics = handle.metrics().unwrap();
    assert_eq!(metrics.error, None);
    let node = &metrics.nodes[0];
    assert!(node.cpu_m.unwrap() > 0 && node.mem_bytes.unwrap() > 0);
    assert!(node.cpu_capacity_m.unwrap() >= node.cpu_m.unwrap());
    let pod = metrics.instances.iter().find(|i| i.mem_bytes > 0).unwrap();
    assert!(pod.workload_id.is_some());
    println!(
        "node {}: {}m of {}m CPU, {} MiB of {} MiB, disk {:?}/{:?}; {} pods measured",
        node.name,
        node.cpu_m.unwrap(),
        node.cpu_capacity_m.unwrap(),
        node.mem_bytes.unwrap() / 1048576,
        node.mem_capacity.unwrap() / 1048576,
        node.disk_used,
        node.disk_capacity,
        metrics.instances.len()
    );

    manager.stop("live").await;
}

#[tokio::test]
#[ignore]
async fn live_10_reads_prometheus_and_alertmanager_through_a_port_forward() {
    let conn = conn().await;
    let prometheus: ServiceRef = "monitoring/prometheus:9090".parse().unwrap();
    let answer: serde_json::Value = http::json(
        &conn.client,
        &prometheus,
        "GET",
        &format!("/api/v1/query?query={}", http::encode("count(up)")),
        &[],
        None,
    )
    .await
    .unwrap();
    assert_eq!(answer["status"], "success");
    let targets: f64 = answer["data"]["result"][0]["value"][1].as_str().unwrap().parse().unwrap();
    assert!(targets >= 1.0);

    let alertmanager: ServiceRef = "monitoring/alertmanager:9093".parse().unwrap();
    let alerts: serde_json::Value =
        http::json(&conn.client, &alertmanager, "GET", "/api/v2/alerts", &[], None).await.unwrap();
    assert!(alerts.is_array());
    println!("prometheus: {targets} targets up; alertmanager: {} alerts", alerts.as_array().unwrap().len());
}

#[tokio::test]
#[ignore]
async fn live_11_reads_configuration_without_secret_values() {
    let conn = conn().await;
    let platform = vec!["platform".to_string()];

    let rules = config::network_policies(&conn.client, Some(&platform)).await.unwrap();
    assert!(rules.iter().any(|r| r.deny_all), "the platform namespace is default-deny");
    assert!(rules.iter().any(|r| r.direction == "ingress" && !r.peers.is_empty()));

    let secrets = config::secrets(&conn.client, Some(&platform)).await.unwrap();
    let with_keys = secrets.iter().find(|s| !s.keys.is_empty()).expect("a secret with keys");
    let json = serde_json::to_string(&secrets).unwrap();
    assert!(json.contains(&with_keys.keys[0].name));
    assert!(!json.contains("\"value\"") && !json.contains("\"data\""));

    let maps = config::configmaps(&conn.client, Some(&platform)).await.unwrap();
    let map = maps.iter().find(|m| !m.keys.is_empty()).unwrap();
    let content = configmap::read(&conn.client, &map.namespace, &map.name).await.unwrap();
    assert_eq!(content.data[&map.keys[0].name].len(), map.keys[0].bytes);

    assert!(config::ingresses(&conn.client, None).await.is_ok());
    assert!(config::certificates(&conn.client, None).await.is_ok());
    println!("{} policy rules, {} secrets, {} configmaps", rules.len(), secrets.len(), maps.len());
}

#[tokio::test]
#[ignore]
async fn live_12_a_tunnel_carries_http_to_a_service_in_the_cluster() {
    use crate::k8s::portforward;
    use crate::tunnel::TunnelManager;

    let conn = conn().await;
    let target: ServiceRef = "monitoring/prometheus:9090".parse().unwrap();
    let tunnels = TunnelManager::default();
    let info = tunnels
        .open("live", "Prometheus", "kube", &target.to_string(), 0, portforward::dial(conn.client.clone(), target.clone()))
        .await
        .unwrap();
    assert!(info.local_port > 1024);

    let url = format!("http://127.0.0.1:{}/-/healthy", info.local_port);
    for _ in 0..3 {
        let response = reqwest::get(&url).await.unwrap();
        assert_eq!(response.status(), 200);
    }
    let again = tunnels
        .open("live", "Prometheus", "kube", &target.to_string(), 0, portforward::dial(conn.client.clone(), target))
        .await
        .unwrap();
    assert_eq!(again.id, info.id, "the same target must reuse its tunnel");
    assert!(tunnels.list(Some("live")).await[0].connections >= 3);

    tunnels.close(&info.id).await.unwrap();
    assert!(reqwest::get(&url).await.is_err(), "a closed tunnel must stop listening");
}

#[tokio::test]
#[ignore]
async fn live_14_reads_the_platform_profile() {
    let Ok(repo) = std::env::var("PANEL_TEST_REPO") else {
        println!("PANEL_TEST_REPO not set: skipped");
        return;
    };
    let pool = pool().await;
    let mut cluster = cluster();
    cluster.repo_path = Some(repo);
    let loaded = crate::profile::load(&pool, &cluster, None).await.unwrap();
    let pipeline = loaded.profile.pipeline.unwrap();
    assert!(pipeline.steps.iter().any(|s| s.rollback.as_deref() == Some("none")));
    let monitoring = loaded.profile.monitoring.unwrap();

    // Every chart query in the profile is one Prometheus accepts.
    let conn = conn().await;
    for panel in &monitoring.panels {
        let answer: serde_json::Value = http::json(
            &conn.client,
            monitoring.prometheus.as_ref().unwrap(),
            "GET",
            &format!("/api/v1/query?query={}", http::encode(&panel.query)),
            &[],
            None,
        )
        .await
        .unwrap();
        assert_eq!(answer["status"], "success", "{}: {answer}", panel.title);
        println!("{}: {} series", panel.title, answer["data"]["result"].as_array().unwrap().len());
    }
    println!("profile from {}: {} steps, {} tunnels, {} data actions", loaded.source, pipeline.steps.len(), loaded.profile.tunnels.len(), loaded.profile.data.len());
}

/// The production path: the API is reached through an SSH tunnel to a server, the kubeconfig
/// is read on that server, and pipeline commands run there. Needs an sshd that can reach the
/// API (PANEL_TEST_SSH_PORT on 127.0.0.1, PANEL_TEST_SSH_KEY = a private key file for root,
/// `/root/kubeconfig` and a git repository in `/root/repo` on it).
#[tokio::test]
#[ignore]
async fn live_20_reaches_the_cluster_through_an_ssh_tunnel() {
    use crate::cluster::model::ACCESS_SSH_TUNNEL;
    use crate::pipeline::executor::Executor;
    use crate::pipeline::runner::{self, Observer};

    let (Ok(port), Ok(key)) = (std::env::var("PANEL_TEST_SSH_PORT"), std::env::var("PANEL_TEST_SSH_KEY")) else {
        println!("PANEL_TEST_SSH_PORT / PANEL_TEST_SSH_KEY not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('s1', 'sshd', '127.0.0.1', ?, 'root', 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();

    let mut cluster = cluster();
    cluster.access_kind = ACCESS_SSH_TUNNEL.to_string();
    cluster.context = None;
    cluster.server_id = Some("s1".to_string());
    cluster.remote_kubeconfig_path = Some("/root/kubeconfig".to_string());
    cluster.repo_path = Some("~/repo".to_string());

    let conn = Arc::new(connect_once(&pool, cluster.clone()).await.unwrap());
    assert!(conn.api_url.starts_with("https://127.0.0.1:"), "{}", conn.api_url);

    // Ordinary calls, a watch (long-lived) and a port-forward (an upgraded connection) all
    // travel through the one SSH tunnel.
    let runtime = KubeRuntime { client: conn.client.clone(), namespaces: None };
    let snapshot = runtime.workloads().await.unwrap();
    assert!(snapshot.errors.is_empty() && snapshot.workloads.len() > 5);
    let collector = Arc::new(Collector::default());
    let emitter: Emitter = collector.clone();
    let manager = WatchManager::default();
    let handle = manager.ensure(conn.clone(), emitter).await;
    until("metrics through the tunnel", || async { handle.metrics().is_some() }).await;
    manager.stop("live").await;
    let answer: serde_json::Value = http::json(
        &conn.client,
        &"monitoring/prometheus:9090".parse::<ServiceRef>().unwrap(),
        "GET",
        "/api/v1/query?query=up",
        &[],
        None,
    )
    .await
    .unwrap();
    assert_eq!(answer["status"], "success");

    // The profile is read on the server as committed, and a step runs there.
    let loaded = crate::profile::load(&pool, &cluster, None).await.unwrap();
    assert_eq!(loaded.profile.name, "over-ssh");
    assert!(loaded.source.contains("root@127.0.0.1"), "{}", loaded.source);
    let executor = Executor::for_cluster(&pool, &cluster).await.unwrap();
    let steps = runner::plan(loaded.profile.pipeline.as_ref().unwrap(), &executor, "~/repo", "v1.2.3", None).unwrap();

    #[derive(Default)]
    struct Lines(Vec<String>, Vec<String>);
    #[async_trait::async_trait]
    impl Observer for Lines {
        async fn step_started(&mut self, _: &str) {}
        fn line(&mut self, _: &str, line: &str) {
            self.0.push(line.to_string());
        }
        async fn step_finished(&mut self, id: &str, status: &str, _: &str) {
            self.1.push(format!("{id}={status}"));
        }
    }
    let mut lines = Lines::default();
    let outcome = runner::execute(&steps, &executor, &mut lines, &std::sync::atomic::AtomicBool::new(false)).await;
    assert_eq!(outcome.error, None);
    assert_eq!(lines.1, ["hello=success"]);
    assert!(lines.0.iter().any(|l| l.starts_with("hello from ") && l.ends_with("v=v1.2.3")), "{:?}", lines.0);
    println!("through SSH: {} workloads; step said: {:?}", snapshot.workloads.len(), lines.0);
}

#[tokio::test]
#[ignore]
async fn live_18_a_local_terminal_uses_this_clusters_context() {
    let pool = pool().await;
    let mut cluster = cluster();
    cluster.repo_path = Some(env!("CARGO_MANIFEST_DIR").to_string());
    let collector = Arc::new(Collector::default());
    let handle = crate::runtime::terminal::start(&pool, &cluster, 120, 30, collector.clone(), "term".into())
        .await
        .unwrap();
    handle
        .input
        .send(ShellInput::Data(b"echo ctx=$(kubectl config current-context) dir=$(basename $PWD)\n".to_vec()))
        .await
        .unwrap();
    let expected = format!("ctx={} dir=src-tauri", cluster.context.clone().unwrap());
    until("kubectl's context", || async { shell_output(&collector, "term").contains(&expected) }).await;
    handle.cancel.cancel();
    until("the shell to end", || async { !collector.named("pty-exit-term").is_empty() }).await;

    cluster.read_only = true;
    assert!(crate::runtime::terminal::start(&pool, &cluster, 80, 24, collector, "ro".into()).await.is_err());
}

/// Set PANEL_TEST_CONTEXT to a context that is not the current one, or this proves nothing.
#[tokio::test]
#[ignore]
async fn live_19_local_steps_use_this_clusters_context() {
    let pool = pool().await;
    let cluster = cluster();
    let executor = crate::pipeline::executor::Executor::for_cluster(&pool, &cluster).await.unwrap();
    let command = "kubectl config current-context";
    assert_eq!(executor.run(command).await.unwrap().stdout.trim(), cluster.context.clone().unwrap());
    let mut seen = String::new();
    executor.stream(command, |chunk| seen.push_str(&chunk)).await.unwrap();
    assert_eq!(seen.trim(), cluster.context.unwrap());
}

/// Needs only a server to sign in to: PANEL_TEST_DOCKER_SSH_PORT, _KEY and _USER.
#[tokio::test]
#[ignore]
async fn live_49_steps_on_a_server_use_the_clusters_kubeconfig() {
    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let mut cluster = cluster();
    cluster.access_kind = crate::cluster::model::ACCESS_SSH_TUNNEL.to_string();
    cluster.server_id = Some(server.id);
    let command = "printf %s \"${KUBECONFIG:-default}\"";
    for (path, expected) in [(Some("/root/my cluster.yaml"), "/root/my cluster.yaml"), (None, "default")] {
        cluster.remote_kubeconfig_path = path.map(Into::into);
        let executor = crate::pipeline::executor::Executor::for_cluster(&pool, &cluster).await.unwrap();
        assert_eq!(executor.run(command).await.unwrap().stdout, expected);
        let mut seen = String::new();
        executor.stream(command, |chunk| seen.push_str(&chunk)).await.unwrap();
        assert_eq!(seen, expected);
    }
}
