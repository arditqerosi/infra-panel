//! Tests against a real cluster. They are ignored by default; run them with
//!
//!   PANEL_TEST_CONTEXT=k3d-platform cargo test --lib live_ -- --ignored --test-threads=1
//!
//! Reads use whatever runs in the cluster. Everything that changes something works in its own
//! namespace, `panel-test`, which the last test removes.

use crate::cluster::model::Cluster;
use crate::cluster::service::{connect_once, ClusterConn};
use crate::db::DbPool;
use crate::events::testing::Collector;
use crate::events::Emitter;
use crate::k8s::portforward::ServiceRef;
use crate::k8s::watch::WatchManager;
use crate::k8s::{actions, autoscale, config, configmap, http, lease};
use crate::runtime::kube::KubeRuntime;
use crate::runtime::model::{LogTarget, ShellTarget};
use crate::runtime::shell::ShellInput;
use crate::runtime::Runtime;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Namespace;
use kube::api::{DeleteParams, Patch, PatchParams};
use kube::Api;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const TEST_NAMESPACE: &str = "panel-test";

pub async fn pool() -> DbPool {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    pool
}

pub fn cluster() -> Cluster {
    Cluster {
        id: "live".into(),
        name: "live".into(),
        access_kind: "kubeconfig".into(),
        // PANEL_TEST_KUBECONFIG: another identity (the panel's own service account) to prove
        // deploy/panel-rbac.yaml grants enough.
        kubeconfig_path: std::env::var("PANEL_TEST_KUBECONFIG").ok(),
        context: std::env::var("PANEL_TEST_CONTEXT").ok(),
        server_id: None,
        remote_kubeconfig_path: None,
        environment: "local".into(),
        read_only: false,
        repo_path: None,
        profile_path: "infra/panel.yaml".into(),
        namespaces: None,
        monitored: false,
        created_at: String::new(),
    }
}

pub async fn conn() -> Arc<ClusterConn> {
    Arc::new(connect_once(&pool().await, cluster()).await.unwrap())
}

async fn apply<K>(api: &Api<K>, name: &str, yaml: &str)
where
    K: kube::Resource + Clone + serde::de::DeserializeOwned + serde::Serialize + std::fmt::Debug,
{
    let object: K = serde_norway::from_str(yaml).unwrap();
    api.patch(name, &PatchParams::apply("panel-test").force(), &Patch::Apply(&object))
        .await
        .unwrap();
}

async fn until<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..120 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("timed out waiting for {what}");
}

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
async fn live_03_prepares_the_test_namespace() {
    let conn = conn().await;
    let client = conn.client.clone();
    apply(
        &Api::<Namespace>::all(client.clone()),
        TEST_NAMESPACE,
        "apiVersion: v1\nkind: Namespace\nmetadata: { name: panel-test }",
    )
    .await;
    apply(
        &Api::<Deployment>::namespaced(client.clone(), TEST_NAMESPACE),
        "sleeper",
        r#"
apiVersion: apps/v1
kind: Deployment
metadata: { name: sleeper, namespace: panel-test }
spec:
  replicas: 1
  selector: { matchLabels: { app: sleeper } }
  template:
    metadata: { labels: { app: sleeper } }
    spec:
      terminationGracePeriodSeconds: 1
      containers:
        - name: main
          image: postgres:18-alpine
          imagePullPolicy: IfNotPresent
          command: ["sh", "-c", "while true; do echo tick; sleep 1; done"]
          resources:
            requests: { cpu: 10m, memory: 16Mi }
            limits: { cpu: 100m, memory: 64Mi }
"#,
    )
    .await;

    let runtime = KubeRuntime {
        client,
        namespaces: Some(vec![TEST_NAMESPACE.to_string()]),
    };
    until("the sleeper pod", || async {
        runtime
            .workloads()
            .await
            .unwrap()
            .workloads
            .iter()
            .any(|w| w.name == "sleeper" && w.status == "healthy")
    })
    .await;

    let snapshot = runtime.workloads().await.unwrap();
    assert!(snapshot.workloads.iter().all(|w| w.namespace == TEST_NAMESPACE));
    let sleeper = snapshot.workloads.iter().find(|w| w.name == "sleeper").unwrap();
    let container = &sleeper.instances[0].containers[0];
    assert_eq!(container.cpu_request_m, Some(10));
    assert_eq!(container.cpu_limit_m, Some(100));
    assert_eq!(container.mem_limit, Some(64 * 1048576));
}

async fn sleeper_pod(runtime: &KubeRuntime) -> String {
    runtime
        .workloads()
        .await
        .unwrap()
        .workloads
        .into_iter()
        .find(|w| w.name == "sleeper")
        .and_then(|w| w.instances.into_iter().find(|i| i.ready))
        .map(|i| i.name)
        .expect("a ready sleeper pod")
}

fn test_runtime(conn: &ClusterConn) -> KubeRuntime {
    KubeRuntime {
        client: conn.client.clone(),
        namespaces: Some(vec![TEST_NAMESPACE.to_string()]),
    }
}

#[tokio::test]
#[ignore]
async fn live_04_follows_logs() {
    let conn = conn().await;
    let runtime = test_runtime(&conn);
    let pod = sleeper_pod(&runtime).await;

    let collector = Arc::new(Collector::default());
    let emitter: Emitter = collector.clone();
    let cancel = CancellationToken::new();
    let target = LogTarget {
        instance: pod,
        namespace: Some(TEST_NAMESPACE.to_string()),
        container: None,
        tail: Some(2),
        previous: false,
    };
    let stop = cancel.clone();
    let task = tokio::spawn(async move { runtime.logs(target, emitter, "log".into(), stop).await });

    tokio::time::sleep(Duration::from_secs(4)).await;
    cancel.cancel();
    task.await.unwrap();

    let lines: Vec<String> = collector
        .named("log")
        .iter()
        .flat_map(|batch| batch["lines"].as_array().unwrap().clone())
        .map(|line| line.as_str().unwrap().to_string())
        .collect();
    // Two old lines, then about one new line a second while following.
    assert!(lines.len() >= 4, "got {lines:?}");
    assert!(lines.iter().all(|line| line == "tick"));
}

#[tokio::test]
#[ignore]
async fn live_05_opens_a_shell() {
    let conn = conn().await;
    let runtime = test_runtime(&conn);
    let pod = sleeper_pod(&runtime).await;

    let collector = Arc::new(Collector::default());
    let emitter: Emitter = collector.clone();
    let handle = runtime
        .shell(
            ShellTarget {
                instance: pod,
                namespace: Some(TEST_NAMESPACE.to_string()),
                container: None,
                cols: 100,
                rows: 30,
            },
            emitter,
            "s1".into(),
        )
        .await
        .unwrap();

    let output = || {
        let bytes: Vec<u8> = collector
            .named("pty-output-s1")
            .iter()
            .flat_map(|chunk| chunk.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect::<Vec<u8>>())
            .collect();
        String::from_utf8_lossy(&bytes).to_string()
    };

    handle
        .input
        .send(ShellInput::Data(b"echo panel-$((40+2)); stty size\n".to_vec()))
        .await
        .unwrap();
    until("the shell to answer", || async { output().contains("panel-42") }).await;
    until("the first terminal size", || async { output().contains("30 100") }).await;

    handle.input.send(ShellInput::Resize(120, 40)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    handle.input.send(ShellInput::Data(b"stty size\n".to_vec())).await.unwrap();
    until("the new terminal size", || async { output().contains("40 120") }).await;

    handle.input.send(ShellInput::Data(b"exit\n".to_vec())).await.unwrap();
    until("the exit event", || async { !collector.named("pty-exit-s1").is_empty() }).await;
}

#[tokio::test]
#[ignore]
async fn live_06_restarts_scales_and_deletes_a_pod() {
    let conn = conn().await;
    let runtime = test_runtime(&conn);
    let id = "Deployment/panel-test/sleeper";

    runtime.scale(id, 2).await.unwrap();
    until("2 replicas", || async {
        runtime.workloads().await.unwrap().workloads.iter().any(|w| w.id == id && w.ready == 2)
    })
    .await;

    let before = sleeper_pod(&runtime).await;
    actions::delete_pod(&conn.client, TEST_NAMESPACE, &before).await.unwrap();
    until("the deleted pod to be replaced", || async {
        let snapshot = runtime.workloads().await.unwrap();
        let workload = snapshot.workloads.iter().find(|w| w.id == id).unwrap();
        workload.ready == 2 && workload.instances.iter().all(|i| i.name != before)
    })
    .await;

    let pods_before: Vec<String> = runtime.workloads().await.unwrap().workloads[0]
        .instances
        .iter()
        .map(|i| i.name.clone())
        .collect();
    runtime.restart(id).await.unwrap();
    until("a rolling restart to replace every pod", || async {
        let snapshot = runtime.workloads().await.unwrap();
        let workload = snapshot.workloads.iter().find(|w| w.id == id).unwrap();
        workload.status == "healthy"
            && workload.instances.len() == 2
            && workload.instances.iter().all(|i| !pods_before.contains(&i.name))
    })
    .await;

    assert!(runtime.scale("DaemonSet/panel-test/x", 1).await.is_err());
    assert!(runtime.scale(id, -1).await.is_err());
}

#[tokio::test]
#[ignore]
async fn live_07_an_autoscaler_blocks_manual_scale_until_paused() {
    let conn = conn().await;
    let client = conn.client.clone();
    let runtime = test_runtime(&conn);
    let id = "Deployment/panel-test/sleeper";
    apply(
        &Api::<HorizontalPodAutoscaler>::namespaced(client.clone(), TEST_NAMESPACE),
        "sleeper",
        r#"
apiVersion: autoscaling/v2
kind: HorizontalPodAutoscaler
metadata: { name: sleeper, namespace: panel-test }
spec:
  scaleTargetRef: { apiVersion: apps/v1, kind: Deployment, name: sleeper }
  minReplicas: 1
  maxReplicas: 4
  metrics:
    - type: Resource
      resource: { name: cpu, target: { type: Utilization, averageUtilization: 80 } }
"#,
    )
    .await;

    let owner = autoscale::find(&client, TEST_NAMESPACE, "Deployment", "sleeper")
        .await
        .unwrap()
        .expect("the HPA owns the deployment");
    assert!(!owner.paused());

    let refused = runtime.scale(id, 3).await.unwrap_err();
    assert!(refused.contains("Pause autoscaling first"), "{refused}");

    autoscale::pause(&client, TEST_NAMESPACE, &owner, 3).await.unwrap();
    until("the paused autoscaler to hold 3", || async {
        let snapshot = runtime.workloads().await.unwrap();
        let workload = snapshot.workloads.iter().find(|w| w.id == id).unwrap();
        workload.ready == 3 && workload.autoscaler.as_ref().is_some_and(|a| a.paused && a.kind == "HPA")
    })
    .await;

    // While paused, a manual scale moves the held number.
    runtime.scale(id, 2).await.unwrap();
    until("the held number to move to 2", || async {
        runtime.workloads().await.unwrap().workloads.iter().any(|w| w.id == id && w.ready == 2 && w.desired == 2)
    })
    .await;

    let paused = autoscale::find(&client, TEST_NAMESPACE, "Deployment", "sleeper").await.unwrap().unwrap();
    assert!(paused.paused());
    autoscale::resume(&client, TEST_NAMESPACE, &paused).await.unwrap();
    let hpa = Api::<HorizontalPodAutoscaler>::namespaced(client.clone(), TEST_NAMESPACE)
        .get("sleeper")
        .await
        .unwrap();
    assert_eq!((hpa.spec.min_replicas, hpa.spec.max_replicas), (Some(1), 4));
    assert!(hpa.metadata.annotations.unwrap_or_default().keys().all(|k| !k.starts_with("infra-panel/")));

    Api::<HorizontalPodAutoscaler>::namespaced(client, TEST_NAMESPACE)
        .delete("sleeper", &DeleteParams::default())
        .await
        .unwrap();
}

#[tokio::test]
#[ignore]
async fn live_08_runs_a_job_again() {
    let conn = conn().await;
    let client = conn.client.clone();
    let jobs = Api::<Job>::namespaced(client.clone(), TEST_NAMESPACE);
    apply(
        &jobs,
        "once",
        r#"
apiVersion: batch/v1
kind: Job
metadata: { name: once, namespace: panel-test }
spec:
  backoffLimit: 0
  template:
    spec:
      restartPolicy: Never
      containers:
        - { name: main, image: "postgres:18-alpine", imagePullPolicy: IfNotPresent, command: ["sh", "-c", "echo done"] }
"#,
    )
    .await;
    let done = || async {
        jobs.get("once").await.ok().and_then(|j| j.status).and_then(|s| s.succeeded) == Some(1)
    };
    until("the job to finish", done).await;
    let first_uid = jobs.get("once").await.unwrap().metadata.uid;

    actions::rerun_job(&client, TEST_NAMESPACE, "once").await.unwrap();
    until("the job to finish again", done).await;
    assert_ne!(jobs.get("once").await.unwrap().metadata.uid, first_uid);
}

#[tokio::test]
#[ignore]
async fn live_09_deploy_lock_excludes_a_second_deployer() {
    let conn = conn().await;
    let client = conn.client.clone();

    let guard = lease::acquire(&client, TEST_NAMESPACE, "panel-deploy", "panel:alice").await.unwrap();
    let second = lease::acquire(&client, TEST_NAMESPACE, "panel-deploy", "ci:run-42").await;
    let refused = second.err().expect("a second deployer must be refused");
    assert!(refused.contains("panel:alice"), "{refused}");

    let lock = lease::status(&client, TEST_NAMESPACE, "panel-deploy").await.unwrap().unwrap();
    assert_eq!((lock.holder.as_str(), lock.expired), ("panel:alice", false));

    guard.release().await;
    assert_eq!(lease::status(&client, TEST_NAMESPACE, "panel-deploy").await.unwrap(), None);
    lease::acquire(&client, TEST_NAMESPACE, "panel-deploy", "ci:run-42")
        .await
        .unwrap()
        .release()
        .await;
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
async fn live_99_removes_the_test_namespace() {
    let conn = conn().await;
    let namespaces = Api::<Namespace>::all(conn.client.clone());
    namespaces.delete(TEST_NAMESPACE, &DeleteParams::default()).await.unwrap();
    until("the test namespace to be gone", || async {
        namespaces.get_opt(TEST_NAMESPACE).await.unwrap().is_none()
    })
    .await;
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

/// A git repository on this machine with a profile whose steps prove what the runner does.
fn scratch_repo() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("panel-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("infra")).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").current_dir(&dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&["init", "--quiet", "-b", "main"]);
    git(&["config", "user.email", "panel@test.invalid"]);
    git(&["config", "user.name", "panel test"]);
    git(&["config", "commit.gpgsign", "false"]);
    let profile = |fail: &str| {
        format!(
            r#"name: scratch
versions: {{ source: commits, branch: main }}
pipeline:
  checkout: true
  env: {{ STAGE: test }}
  version_env: IMAGE_SHA
  lock: {{ namespace: panel-test, name: scratch-deploy }}
  steps:
    - {{ id: one, name: First, run: 'echo "stage=$STAGE sha=$IMAGE_SHA"; cat marker.txt' }}
    - {{ id: two, run: 'echo before; {fail}' }}
    - {{ id: three, run: 'echo three', rollback: none }}
data:
  - {{ id: files, name: Files, kind: command, run: 'ls infra' }}
  - id: uname
    name: Kernel
    kind: exec
    target: {{ namespace: panel-test, selector: app=sleeper }}
    command: [uname, -s]
"#
        )
    };
    std::fs::write(dir.join("marker.txt"), "v1\n").unwrap();
    std::fs::write(dir.join("infra/panel.yaml"), profile("true")).unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "feat: first"]);
    std::fs::write(dir.join("marker.txt"), "v2\n").unwrap();
    std::fs::write(dir.join("infra/panel.yaml"), profile("exit 4")).unwrap();
    git(&["commit", "--quiet", "-am", "feat: second, whose step two fails"]);
    // `origin` is the repository itself: the runner fetches before it lists and checks out.
    git(&["remote", "add", "origin", dir.to_str().unwrap()]);
    git(&["fetch", "--quiet", "origin"]);
    dir
}

#[tokio::test]
#[ignore]
async fn live_13_runs_a_pipeline_with_the_lock_and_records_every_step() {
    use crate::cluster::service::ClusterManager;
    use crate::pipeline::model::PipelineRun;
    use crate::pipeline::{commands, executor::Executor, repository, versions};
    use std::sync::atomic::AtomicBool;

    let repo = scratch_repo();
    let pool = pool().await;
    crate::pipeline::repository::migrate(&pool).await.unwrap();
    let mut cluster = cluster();
    cluster.repo_path = Some(repo.to_string_lossy().to_string());
    crate::cluster::repository::save(&pool, &cluster).await.unwrap();
    let clusters = Arc::new(ClusterManager::default());

    let loaded = crate::profile::load(&pool, &cluster, None).await.unwrap();
    let list = versions::list(&Executor::Local, cluster.repo_path.as_deref().unwrap(), loaded.profile.versions.as_ref().unwrap())
        .await
        .unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].current && list[0].subject.contains("second"));
    let (bad, good) = (list[0].id.clone(), list[1].id.clone());

    let start = |version: String, kind: &str, only: Option<&'static str>| {
        let (pool, clusters, kind) = (pool.clone(), clusters.clone(), kind.to_string());
        async move {
            let mut prepared = commands::prepare(&pool, "live", &version, only).await.unwrap();
            if kind == "with-backup" {
                prepared.backup_to = Some(std::env::temp_dir().join(format!("live-13-{}", uuid::Uuid::new_v4())));
            }
            let run = PipelineRun {
                id: uuid::Uuid::new_v4().to_string(),
                cluster_id: "live".into(),
                version,
                kind,
                status: "running".into(),
                started_at: String::new(),
                finished_at: None,
                error: None,
            };
            sqlx::query("INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at) VALUES (?, 'live', ?, ?, 'running', '')")
                .bind(&run.id).bind(&run.version).bind(&run.kind).execute(&pool).await.unwrap();
            for (position, step) in prepared.steps.iter().enumerate() {
                sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, ?, ?, ?, 'pending')")
                    .bind(&run.id).bind(&step.id).bind(position as i64).bind(&step.name).execute(&pool).await.unwrap();
            }
            if prepared.backup_to.is_some() {
                sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, 'panel-backup', -1, 'b', 'pending')")
                    .bind(&run.id).execute(&pool).await.unwrap();
            }
            let collector = Arc::new(Collector::default());
            let emitter: Emitter = collector.clone();
            let outcome = commands::run(pool.clone(), clusters, emitter, prepared, run.clone(), Arc::new(AtomicBool::new(false))).await;
            (outcome, repository::detail(&pool, &run.id).await.unwrap(), collector)
        }
    };
    let statuses = |detail: &crate::pipeline::model::RunDetail| {
        detail.steps.iter().map(|s| format!("{}={}", s.step_id, s.status)).collect::<Vec<_>>().join(" ")
    };

    // The older commit: its own profile (step two passes) and its own files (marker v1).
    let (outcome, detail, collector) = start(good.clone(), "rollback", None).await;
    assert_eq!(outcome.error, None);
    assert_eq!(statuses(&detail), "checkout=success one=success two=success three=success");
    let one = detail.steps[1].log.clone().unwrap();
    assert_eq!(one, format!("stage=test sha={good}\nv1"));
    let lines = collector.named(&format!("pipeline:{}", detail.run.id));
    assert!(lines.iter().any(|e| e["line"] == "three"));

    // The newer commit fails in step two: the rest is skipped, the lock is given back.
    let (outcome, detail, _) = start(bad.clone(), "deploy", None).await;
    assert_eq!(outcome.status, "failed");
    assert_eq!(outcome.error.as_deref(), Some("'two' failed: Command exited with status 4"));
    assert_eq!(statuses(&detail), "checkout=success one=success two=failed three=skipped");
    assert!(detail.steps[1].log.as_deref().unwrap().ends_with("v2"));
    assert!(detail.steps[2].log.as_deref().unwrap().starts_with("before\n"));
    let client = clusters.get(&pool, "live").await.unwrap().client.clone();
    assert_eq!(lease::status(&client, TEST_NAMESPACE, "scratch-deploy").await.unwrap(), None);

    // Databases are backed up first. One that cannot be read stops the deploy before it starts.
    let (outcome, detail, _) = start(good.clone(), "with-backup", None).await;
    assert_eq!(outcome.error, None);
    assert_eq!(statuses(&detail), "panel-backup=success checkout=success one=success two=success three=success");
    let pods = kube::Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client.clone(), TEST_NAMESPACE);
    let closed = serde_json::json!({ "metadata": { "name": "closed-cache" }, "spec": { "terminationGracePeriodSeconds": 1, "containers": [{ "name": "main", "image": "redis:8",
        "command": ["sh", "-c", "P=x; exec redis-server --requirepass \"$P$P\""] }] } });
    pods.create(&Default::default(), &serde_json::from_value(closed).unwrap()).await.unwrap();
    until("the closed Redis runs", || async { pods.get("closed-cache").await.is_ok_and(|p| crate::k8s::snapshot::pod_status(&p).1) }).await;
    let (outcome, detail, _) = start(bad.clone(), "with-backup", None).await;
    pods.delete("closed-cache", &Default::default()).await.unwrap();
    assert!(outcome.error.unwrap().contains("nothing was deployed"));
    assert_eq!(statuses(&detail), "panel-backup=failed checkout=skipped one=skipped two=skipped three=skipped");
    assert!(detail.steps[0].log.as_deref().unwrap().contains("REDIS_PASSWORD"), "{:?}", detail.steps[0].log);
    assert_eq!(lease::status(&client, TEST_NAMESPACE, "scratch-deploy").await.unwrap(), None);
    // The rest of the test goes on from the newer commit.
    start(bad.clone(), "deploy", None).await;

    // One step again, on what is checked out.
    let (outcome, detail, _) = start(bad.clone(), "step", Some("one")).await;
    assert_eq!(outcome.status, "success");
    assert_eq!(statuses(&detail), "one=success");

    // A changed tracked file stops the checkout before it moves anything.
    std::fs::write(repo.join("marker.txt"), "edited by hand\n").unwrap();
    let (outcome, detail, _) = start(good.clone(), "deploy", None).await;
    assert_eq!(outcome.status, "failed");
    assert!(detail.steps[0].log.as_deref().unwrap().contains("uncommitted changes"));
    assert_eq!(std::fs::read_to_string(repo.join("marker.txt")).unwrap(), "edited by hand\n");
    std::fs::write(repo.join("marker.txt"), "v2\n").unwrap();

    // Someone else deploying: the run does not start a single step.
    let held = lease::acquire(&client, TEST_NAMESPACE, "scratch-deploy", "ci:run-7").await.unwrap();
    let (outcome, detail, _) = start(good, "deploy", None).await;
    assert_eq!(outcome.status, "failed");
    assert!(outcome.error.unwrap().contains("ci:run-7"));
    assert!(detail.steps.iter().all(|s| s.status == "skipped"));
    held.release().await;

    // A data action of kind `exec` runs in a ready pod that matches its selector.
    let action = loaded.profile.data.iter().find(|a| a.id == "uname").unwrap();
    let output = crate::dataops::exec_in_pod(&client, action).await.unwrap();
    assert!(output.ok);
    assert_eq!(output.output.trim(), "Linux");

    std::fs::remove_dir_all(repo).unwrap();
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

fn shell_output(collector: &Collector, session: &str) -> String {
    let bytes: Vec<u8> = collector
        .named(&format!("pty-output-{session}"))
        .iter()
        .flat_map(|chunk| chunk.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect::<Vec<u8>>())
        .collect();
    String::from_utf8_lossy(&bytes).to_string()
}

#[tokio::test]
#[ignore]
async fn live_15_edits_a_workload_as_yaml() {
    use crate::k8s::yaml;
    let conn = conn().await;
    let id = "Deployment/panel-test/sleeper";
    // An earlier run may have left the label.
    let clean = serde_json::json!({ "metadata": { "labels": { "edited-by": null } } });
    Api::<Deployment>::namespaced(conn.client.clone(), TEST_NAMESPACE)
        .patch("sleeper", &PatchParams::default(), &Patch::Merge(&clean))
        .await
        .unwrap();
    let before = yaml::read(&conn.client, id).await.unwrap();
    assert!(before.contains("name: sleeper") && !before.contains("managedFields") && !before.contains("\nstatus:"));

    let edited = before.replacen("metadata:\n", "metadata:\n  labels:\n    edited-by: panel\n", 1);
    let edited = if serde_norway::from_str::<serde_json::Value>(&edited).is_ok() {
        edited
    } else {
        before.replacen("  labels:\n", "  labels:\n    edited-by: panel\n", 1)
    };
    let checked = yaml::replace(&conn.client, id, &edited, true).await.unwrap();
    assert!(checked.contains("edited-by: panel"));
    assert!(!yaml::read(&conn.client, id).await.unwrap().contains("edited-by"), "a dry run changes nothing");

    yaml::replace(&conn.client, id, &edited, false).await.unwrap();
    assert!(yaml::read(&conn.client, id).await.unwrap().contains("edited-by: panel"));
    // The same text again carries the old version: somebody else's change must not be lost.
    let conflict = yaml::replace(&conn.client, id, &before, false).await.unwrap_err();
    assert!(conflict.contains("modified"), "{conflict}");
    let invalid = yaml::replace(&conn.client, id, &before.replace("replicas: ", "replicas: -"), true).await;
    assert!(invalid.is_err());
}

#[tokio::test]
#[ignore]
async fn live_16_pauses_and_resumes_keda() {
    let conn = conn().await;
    let client = conn.client.clone();
    if !crate::k8s::watch::has_keda(&client).await {
        println!("KEDA is not installed: skipped");
        return;
    }
    let runtime = test_runtime(&conn);
    let id = "Deployment/panel-test/sleeper";
    let api: Api<kube::api::DynamicObject> =
        Api::namespaced_with(client.clone(), TEST_NAMESPACE, &crate::k8s::watch::scaled_object_resource());
    apply_dynamic(
        &api,
        "sleeper",
        r#"
apiVersion: keda.sh/v1alpha1
kind: ScaledObject
metadata: { name: sleeper, namespace: panel-test }
spec:
  scaleTargetRef: { name: sleeper }
  minReplicaCount: 1
  maxReplicaCount: 4
  triggers:
    - type: cron
      metadata: { timezone: UTC, start: "0 0 1 1 *", end: "1 0 1 1 *", desiredReplicas: "1" }
"#,
    )
    .await;
    let find = || async { autoscale::find(&client, TEST_NAMESPACE, "Deployment", "sleeper").await.unwrap() };
    until("KEDA to own the deployment", || async {
        find().await.is_some_and(|o| o.describe().contains("KEDA") && !o.paused())
    })
    .await;
    let owner = find().await.unwrap();
    assert!(runtime.scale(id, 3).await.unwrap_err().contains("Pause autoscaling first"));

    autoscale::pause(&client, TEST_NAMESPACE, &owner, 3).await.unwrap();
    until("KEDA to hold 3", || async {
        runtime.workloads().await.unwrap().workloads.iter().any(|w| {
            w.id == id && w.ready == 3 && w.autoscaler.as_ref().is_some_and(|a| a.paused && a.kind == "KEDA")
        })
    })
    .await;

    let paused = find().await.unwrap();
    assert!(paused.paused());
    autoscale::resume(&client, TEST_NAMESPACE, &paused).await.unwrap();
    until("KEDA to run again", || async { find().await.is_some_and(|o| !o.paused()) }).await;
    api.delete("sleeper", &DeleteParams::default()).await.unwrap();
    println!("KEDA: held 3 while paused, resumed");
}

async fn apply_dynamic(api: &Api<kube::api::DynamicObject>, name: &str, yaml: &str) {
    let object: kube::api::DynamicObject = serde_norway::from_str(yaml).unwrap();
    api.patch(name, &PatchParams::apply("panel-test").force(), &Patch::Apply(&object))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore]
async fn live_17_silences_a_firing_alert() {
    let conn = conn().await;
    apply(
        &Api::<Deployment>::namespaced(conn.client.clone(), TEST_NAMESPACE),
        "alertmanager",
        r#"
apiVersion: apps/v1
kind: Deployment
metadata: { name: alertmanager, namespace: panel-test }
spec:
  selector: { matchLabels: { app: alertmanager } }
  template:
    metadata: { labels: { app: alertmanager } }
    spec:
      containers:
        - name: alertmanager
          image: prom/alertmanager:v0.28.1
          ports: [ { containerPort: 9093 } ]
          readinessProbe: { httpGet: { path: /-/ready, port: 9093 } }
"#,
    )
    .await;
    apply(
        &Api::<k8s_openapi::api::core::v1::Service>::namespaced(conn.client.clone(), TEST_NAMESPACE),
        "alertmanager",
        r#"
apiVersion: v1
kind: Service
metadata: { name: alertmanager, namespace: panel-test }
spec: { selector: { app: alertmanager }, ports: [ { port: 9093 } ] }
"#,
    )
    .await;
    let runtime = test_runtime(&conn);
    until("Alertmanager", || async {
        runtime.workloads().await.unwrap().workloads.iter().any(|w| w.name == "alertmanager" && w.ready == 1)
    })
    .await;

    let target: ServiceRef = "panel-test/alertmanager:9093".parse().unwrap();
    let alert = serde_json::json!([{
        "labels": { "alertname": "PanelTest", "severity": "critical", "pod": "a=\"b\"" },
        "annotations": { "summary": "from the live test" },
    }]);
    let _: Result<serde_json::Value, String> =
        http::json(&conn.client, &target, "POST", "/api/v2/alerts", &[], Some(&alert)).await;
    let read = || async {
        let answer: serde_json::Value =
            http::json(&conn.client, &target, "GET", "/api/v2/alerts", &[], None).await.unwrap();
        crate::monitoring::parse_alerts(&answer)
    };
    until("the alert to fire", || async { read().await.iter().any(|a| a.state == "active") }).await;
    let labels = read().await[0].labels.clone();
    let id = crate::monitoring::post_silence(&conn.client, &target, &labels, 30, "").await.unwrap();
    assert!(!id.is_empty());
    until("the silence", || async { read().await.iter().all(|a| a.state == "suppressed") }).await;
    Api::<Deployment>::namespaced(conn.client.clone(), TEST_NAMESPACE)
        .delete("alertmanager", &DeleteParams::default())
        .await
        .unwrap();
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

/// Needs a server with Docker, Compose, git and SFTP: PANEL_TEST_DOCKER_SSH_PORT, _KEY and _USER.
#[tokio::test]
#[ignore]
async fn live_30_works_with_a_compose_server() {
    use crate::deployment::{auto, service as deploy};
    use crate::project::model::Project;
    use crate::runtime::compose::{deploy_script, discover, ComposeRuntime};
    use crate::server::{files, service};
    use std::collections::BTreeMap;

    let var = |name: &str| std::env::var(format!("PANEL_TEST_DOCKER_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user)) = (var("PORT"), var("KEY"), var("USER")) else {
        println!("PANEL_TEST_DOCKER_SSH_* not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('live-docker', 'docker', '127.0.0.1', ?, ?, 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(user)
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let server = service::find(&pool, "live-docker").await.unwrap();
    let conn = service::ssh_connect(&server).await.unwrap();

    // A repository with two commits, cloned the way a deployed project is.
    let setup = conn
        .execute_full(
            r#"set -e; rm -rf ~/origin ~/shop; git init -q -b main ~/origin; cd ~/origin
git config user.email t@example.com; git config user.name t
cat > compose.yml <<'YAML'
services:
  web:
    image: busybox:1.37
    init: true
    command: ["sh", "-c", "echo version one; sleep 3600"]
    environment: { SECRET: "${SECRET-unset}", PLAIN: "${PLAIN-unset}" }
YAML
git add .; git commit -qm one; sed -i 's/version one/version two/' compose.yml; git commit -qam two
git clone -q ~/origin ~/shop; cd ~/shop; git reset -q --hard HEAD~1; echo PLAIN=from-dotenv > .env; pwd"#,
        )
        .await
        .unwrap();
    assert_eq!(setup.status, 0, "{}", setup.stderr);
    let project = Project {
        id: "p".into(),
        server_id: server.id.clone(),
        name: "shop".into(),
        repo_url: Some("origin".into()),
        branch: "main".into(),
        deploy_path: setup.stdout.trim().to_string(),
        compose_file: "compose.yml".into(),
        pre_deploy: None,
        post_deploy: None,
        auto_deploy: true,
        discovered: false,
        environment: None,
        backup_before_deploy: false,
        backup_schedule: None,
        backup_hour: 3,
        backup_copy_to: None,
        deployed_by: "app".into(),
        only_when_ci_passed: false,
        created_at: String::new(),
    };

    // Auto-deploy sees the commit that is not deployed yet, then nothing more.
    let check = || async { auto::new_commit(&conn.execute(&auto::check_command(&project)).await.unwrap()) };
    let newest = check().await.expect("a new commit");
    let first = conn.execute("cd ~/shop && git rev-parse HEAD").await.unwrap().trim().to_string();

    let secret = "it's \"$HOME\" \\ a$b\ntwo";
    let variables = BTreeMap::from([("SECRET".to_string(), secret.to_string())]);
    let deployed = |commit: Option<String>| {
        let (conn, project, variables) = (&conn, &project, &variables);
        async move {
            assert!(deploy::write_variables(conn, project, variables).await.unwrap());
            conn.execute_streaming(&deploy_script(project, commit.as_deref(), true), |_| {}).await.unwrap();
            conn.execute("cd ~/shop && docker compose logs web --no-log-prefix").await.unwrap()
        }
    };
    assert!(deployed(None).await.contains("version two"));
    assert_eq!(check().await, None);
    let seen = conn
        .execute_full("cd ~/shop && docker compose exec -T web printenv PLAIN SECRET; stat -c %a .env.panel")
        .await
        .unwrap();
    assert_eq!(seen.stdout, format!("from-dotenv\n{secret}\n600\n"));

    // Rollback goes to the first commit's code.
    assert!(deployed(Some(first.clone())).await.contains("version one"));
    assert_eq!(conn.execute("cd ~/shop && git rev-parse HEAD").await.unwrap().trim(), first);
    assert_ne!(first, newest);

    // The containers panel.
    let runtime = ComposeRuntime { server: service::find(&pool, "live-docker").await.unwrap() };
    let snapshot = runtime.workloads().await.unwrap();
    let web = snapshot.workloads.iter().find(|w| w.id == "ComposeService/shop/web").expect("the web service");
    assert_eq!((web.status.as_str(), web.ready), ("healthy", 1));
    let metrics = runtime.metrics().await.unwrap();
    assert!(metrics.nodes[0].mem_capacity.unwrap() > 0 && metrics.nodes[0].disk_capacity.unwrap() > 0);
    assert_eq!(metrics.instances[0].workload_id.as_deref(), Some("ComposeService/shop/web"));
    runtime.scale(&web.id, 2).await.unwrap();
    assert_eq!(runtime.workloads().await.unwrap().workloads[0].ready, 2);
    runtime.restart(&web.id).await.unwrap();
    assert!(discover(&conn).await.unwrap().iter().any(|p| p.deploy_path == project.deploy_path));

    // Logs and a shell.
    let collector = Arc::new(Collector::default());
    let instance = runtime.workloads().await.unwrap().workloads[0].instances[0].name.clone();
    let cancel = CancellationToken::new();
    let target = LogTarget { instance: instance.clone(), namespace: None, container: None, tail: Some(5), previous: false };
    let logs = runtime.logs(target, collector.clone(), "log".into(), cancel.clone());
    let _ = tokio::time::timeout(Duration::from_secs(3), logs).await;
    cancel.cancel();
    assert!(collector.named("log").iter().any(|b| b["lines"].to_string().contains("version one")));
    let target = ShellTarget { instance, namespace: None, container: None, cols: 80, rows: 24 };
    let shell = runtime.shell(target, collector.clone(), "c".into()).await.unwrap();
    shell.input.send(ShellInput::Data(b"echo in-$((40+2))\n".to_vec())).await.unwrap();
    until("the container's shell", || async { shell_output(&collector, "c").contains("in-42") }).await;
    shell.cancel.cancel();

    // Files.
    let session = service::ssh_session(&server).await.unwrap();
    let sftp = session.open_sftp().await.unwrap();
    let folder = files::list(&sftp, "shop").await.unwrap();
    assert_eq!(folder.path, project.deploy_path);
    assert!(folder.entries[0].is_dir && folder.entries.iter().any(|e| e.name == "compose.yml" && e.size > 0));
    let env_file = format!("{}/.env", folder.path);
    conn.execute(&format!("chmod 640 {env_file}")).await.unwrap();
    assert_eq!(files::read_text(&sftp, &env_file).await.unwrap(), "PLAIN=from-dotenv\n");
    files::write(&sftp, &env_file, "SHORT=ü\n".as_bytes()).await.unwrap();
    assert_eq!(files::read_text(&sftp, &env_file).await.unwrap(), "SHORT=ü\n");
    assert_eq!(conn.execute(&format!("stat -c %a {env_file}")).await.unwrap().trim(), "640");
    assert!(files::list(&sftp, "/root/nothing").await.is_err());

    // Without variables the file goes away again.
    assert!(!deploy::write_variables(&conn, &project, &BTreeMap::new()).await.unwrap());
    assert!(!folder.entries.is_empty() && files::read_text(&sftp, &format!("{}/.env.panel", folder.path)).await.is_err());
    conn.execute("cd ~/shop && docker compose down -t 1").await.unwrap();
}

/// The server of `live_30`, with Postgres, MariaDB and MySQL images. Its own folder and project.
#[tokio::test]
#[ignore]
async fn live_31_backs_up_and_restores_databases() {
    use crate::backup::service::{self as backup, Busy, Kind, Reason};
    use crate::project::model::Project;
    use crate::server::monitor::tests::{look_command, read_problems};
    use crate::server::service;

    let var = |name: &str| std::env::var(format!("PANEL_TEST_DOCKER_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user)) = (var("PORT"), var("KEY"), var("USER")) else {
        println!("PANEL_TEST_DOCKER_SSH_* not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('live-db', 'db', '127.0.0.1', ?, ?, 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(user)
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let server = service::find(&pool, "live-db").await.unwrap();
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let sh = |command: String| {
        let session = &session;
        async move {
            let out = session.execute_full(&command).await.unwrap();
            assert_eq!(out.status, 0, "{command}\n{}\n{}", out.stdout, out.stderr);
            out.stdout.trim().to_string()
        }
    };
    sh(r#"rm -rf ~/dbs ~/.deployment-backups/live-p; mkdir -p ~/dbs/secrets; cd ~/dbs; echo -n "s3cr't" > secrets/pw
cat > compose.yml <<'YAML'
services:
  pg: { image: "postgres:17-alpine", environment: { POSTGRES_USER: shop, POSTGRES_PASSWORD: "${PW:?needed}" } }
  old:
    image: postgres:14-alpine
    environment: { POSTGRES_PASSWORD_FILE: /run/pw, POSTGRES_DB: legacy }
    volumes: ["./secrets/pw:/run/pw:ro"]
  maria: { image: "mariadb:11", environment: { MARIADB_ROOT_PASSWORD: "a'b $$x", MARIADB_DATABASE: app } }
  my: { image: "mysql:8.4", environment: { MYSQL_RANDOM_ROOT_PASSWORD: "1", MYSQL_USER: u, MYSQL_PASSWORD: pw, MYSQL_DATABASE: app } }
  cache: { image: "redis:8", command: "redis-server --requirepass 's3c$PW'" }
  notes: { image: "python:3.13-alpine", init: true, command: ["sleep", "3600"], volumes: ["./notes:/data"] }
  web: { image: "busybox:1.37", init: true, command: ["sleep", "3600"] }
YAML
mkdir notes; echo "PW=x" > .env.panel; docker compose --env-file .env.panel up -d --quiet-pull 2>&1"#.into()).await;
    let project = Project {
        id: "live-p".into(),
        server_id: server.id.clone(),
        name: "dbs".into(),
        repo_url: None,
        branch: "main".into(),
        deploy_path: "~/dbs".into(),
        compose_file: "compose.yml".into(),
        pre_deploy: None,
        post_deploy: None,
        auto_deploy: false,
        discovered: false,
        environment: None,
        backup_before_deploy: true,
        backup_schedule: None,
        backup_hour: 3,
        backup_copy_to: None,
        deployed_by: "app".into(),
        only_when_ci_passed: false,
        created_at: String::new(),
    };
    let pg = |sql: &str| format!("docker exec dbs-pg-1 psql -X -At -v ON_ERROR_STOP=1 -U shop -c {}", crate::ssh::shell_quote(sql));
    let old = |sql: &str| format!("docker exec dbs-old-1 psql -X -At -v ON_ERROR_STOP=1 -U postgres -d legacy -c {}", crate::ssh::shell_quote(sql));
    let maria = |sql: &str| {
        let sql = crate::ssh::shell_quote(sql);
        format!(r#"docker exec -e MYSQL_PWD="a'b \$x" dbs-maria-1 mariadb -u root -N -B app -e {sql}"#)
    };
    let my = |sql: &str| format!("docker exec -e MYSQL_PWD=pw dbs-my-1 mysql -h 127.0.0.1 -u u -N -B app -e {}", crate::ssh::shell_quote(sql));
    for command in [pg("SELECT 1"), old("SELECT 1"), maria("SELECT 1"), my("SELECT 1")] {
        until(&command, || async { session.execute_full(&command).await.unwrap().status == 0 }).await;
    }
    // The images restart once after their first start: only a server on the network is the final one.
    sh("for c in pg old; do for i in $(seq 60); do docker exec dbs-$c-1 pg_isready -q -h 127.0.0.1 && break; sleep 1; done; done; for i in $(seq 60); do docker exec -e MYSQL_PWD=\"a'b \\$x\" dbs-maria-1 mariadb -h 127.0.0.1 -u root -e 'SELECT 1' >/dev/null 2>&1 && break; sleep 1; done".into()).await;

    sh(pg("CREATE EXTENSION pg_trgm; CREATE SCHEMA \"Odd one\"; CREATE TABLE \"Odd one\".t (id int); CREATE TABLE users (id serial PRIMARY KEY, name text); INSERT INTO users (name) VALUES ('ann'), ('$HOME ''x'' \\ ü'); CREATE INDEX ON users USING gin (name gin_trgm_ops); CREATE ROLE reader; GRANT SELECT ON users TO reader; ALTER DATABASE shop SET work_mem = '7MB'; SELECT lo_from_bytea(4242, 'blob')")).await;
    sh(old("CREATE TABLE t (n int); INSERT INTO t VALUES (1)")).await;
    sh(maria("CREATE TABLE t (n int, s varchar(20) CHARACTER SET utf8mb4); INSERT INTO t VALUES (1, 'ü😀'); CREATE VIEW v AS SELECT n FROM t; CREATE TRIGGER g BEFORE INSERT ON t FOR EACH ROW SET NEW.n = NEW.n + 1; ALTER DATABASE app COLLATE utf8mb4_bin")).await;
    sh(my("CREATE TABLE t (n int); INSERT INTO t VALUES (1)")).await;

    let cache = |command: &str| format!("docker exec -e REDISCLI_AUTH=s3cx dbs-cache-1 redis-cli {command}");
    let notes = |sql: &str| format!("docker exec dbs-notes-1 python3 -c {}", crate::ssh::shell_quote(&format!("import sqlite3; c = sqlite3.connect('/data/n.db'); print(c.execute('{sql}').fetchall()); c.commit()")));
    sh(cache("set k one")).await;
    sh(notes("CREATE TABLE t AS SELECT 1 AS n")).await;
    let databases = backup::databases(&session, &project).await.unwrap();
    let mut found: Vec<_> = databases.iter().map(|d| (d.service.as_str(), d.name.as_str(), d.kind)).collect();
    found.sort_by_key(|d| d.0);
    assert_eq!(found, vec![("cache", "redis", Kind::Redis), ("maria", "app", Kind::Mysql), ("my", "app", Kind::Mysql), ("notes", "data.n.db", Kind::Sqlite), ("old", "legacy", Kind::Postgres), ("pg", "shop", Kind::Postgres)]);
    assert_eq!(backup::dump_all(&session, &project, Reason::Manual).await.unwrap().databases.len(), 6);
    let backups = backup::list(&session, &project.id).await.unwrap();
    assert_eq!(backups.len(), 6, "{backups:?}");
    assert!(backups.iter().all(|b| b.bytes > 100 && b.path.starts_with("/root/.deployment-backups/live-p/")));
    assert_eq!(sh(format!("stat -c %a {}", backups[0].path)).await, "600");
    let file = |service: &str| backups.iter().find(|b| b.service == service).unwrap().file.clone();

    // A migration that must be undone: a changed table, a new one, and a schema that is gone.
    sh(pg("ALTER TABLE users ADD COLUMN age int; DELETE FROM users WHERE id = 1; CREATE TABLE added (id int); DROP SCHEMA \"Odd one\" CASCADE; CREATE PUBLICATION p FOR TABLE users; SELECT lo_unlink(4242)")).await;
    let before = backup::restore(&session, &project, "pg", "shop", &file("pg")).await.unwrap();
    assert!(before.ends_with("-restore.dump"));
    assert_eq!(sh(pg("SELECT id || name FROM users ORDER BY id")).await, "1ann\n2$HOME 'x' \\ ü");
    let state = "SELECT to_regclass('added') IS NULL, to_regclass('\"Odd one\".t') IS NOT NULL, has_table_privilege('reader', 'users', 'SELECT'), current_setting('work_mem'), convert_from(lo_get(4242), 'UTF8'), (SELECT nspowner::regrole FROM pg_namespace WHERE nspname = 'public'), nextval('users_id_seq'), (SELECT count(*) FROM pg_publication)";
    assert_eq!(sh(pg(state)).await, "t|t|t|7MB|blob|pg_database_owner|3|0");
    // And back again, from the backup that was made on the way.
    backup::restore(&session, &project, "pg", "shop", &before).await.unwrap();
    assert_eq!(sh(pg("SELECT count(*), max(age) IS NULL, to_regclass('added') IS NOT NULL FROM users")).await, "1|t|t");

    // A damaged backup changes nothing, in either kind.
    sh("cd ~/.deployment-backups/live-p; f=$(ls pg/shop/*-manual.dump); n=$(stat -c %s $f); head -c $((n * 9 / 10)) $f > x; mv x $f; f=$(ls maria/app/*-manual.sql.gz); cp $f keep; gunzip -c keep | head -c 900 | gzip > $f".into()).await;
    let refused = backup::restore(&session, &project, "pg", "shop", &file("pg")).await.unwrap_err();
    assert!(refused.starts_with("Nothing was changed."), "{refused}");
    assert_eq!(sh(pg("SELECT count(*) FROM users")).await, "1");
    sh(maria("INSERT INTO t VALUES (5, 'later')")).await;
    let refused = backup::restore(&session, &project, "maria", "app", &file("maria")).await.unwrap_err();
    assert!(refused.starts_with("Nothing was changed.") && refused.contains("not complete"), "{refused}");
    assert_eq!(sh(maria("SELECT GROUP_CONCAT(n ORDER BY n) FROM t")).await, "1,6");
    // One that is whole but fails half way: the database goes back to what it was.
    sh("cd ~/.deployment-backups/live-p/maria/app; f=$(ls *-manual.sql.gz); { gunzip -c ../../keep | grep -v 'Dump completed'; echo 'NOT SQL;'; echo '-- Dump completed'; } | gzip > $f".into()).await;
    let refused = backup::restore(&session, &project, "maria", "app", &file("maria")).await.unwrap_err();
    assert!(refused.contains("was put back as it was"), "{refused}");
    assert_eq!(sh(maria("SELECT GROUP_CONCAT(n ORDER BY n) FROM t")).await, "1,6");
    sh("cd ~/.deployment-backups/live-p; mv keep $(ls maria/app/*-manual.sql.gz)".into()).await;

    sh(my("INSERT INTO t VALUES (2); CREATE TABLE added (n int)")).await;
    sh(old("INSERT INTO t VALUES (2); CREATE TABLE added (n int)")).await;
    sh(cache("set k two")).await;
    sh(notes("DROP TABLE t")).await;
    for (service, name) in [("maria", "app"), ("my", "app"), ("old", "legacy"), ("cache", "redis"), ("notes", "data.n.db")] {
        backup::restore(&session, &project, service, name, &file(service)).await.unwrap();
    }
    assert_eq!(sh(maria("SELECT CONCAT(n, s, @@collation_database) FROM t; SELECT * FROM v; INSERT INTO t VALUES (7, ''); SELECT max(n) FROM t")).await, "1ü😀utf8mb4_bin\n1\n8");
    assert_eq!(sh(cache("get k")).await, "one");
    assert_eq!(sh(notes("SELECT * FROM t")).await, "[(1,)]");
    assert_eq!(sh(my("SHOW TABLES; SELECT n FROM t")).await, "t\n1");
    assert_eq!(sh(old("SELECT n, to_regclass('added') IS NULL FROM t")).await, "1|t");

    // The app's own backups are thinned out, a person's are not; nothing half made stays behind.
    sh("cd ~/.deployment-backups/live-p/old/legacy; for i in $(seq 10 25); do cp *-manual.dump 202001${i}T000000000Z-deploy.dump; cp *-manual.dump 202001${i}T000000000Z-restore.dump; done".into()).await;
    backup::dump_all(&session, &project, Reason::BeforeDeploy).await.unwrap();
    // The oldest one is about to be thinned out itself: it must still be there to be restored.
    backup::restore(&session, &project, "old", "legacy", "20200110T000000000Z-restore.dump").await.unwrap();
    let kept = backup::list(&session, &project.id).await.unwrap();
    let count = |reason: &str| kept.iter().filter(|b| b.service == "old" && b.reason == reason).count();
    assert_eq!((count("deploy"), count("manual"), count("restore")), (10, 1, 10));
    assert_eq!(sh("cd ~/.deployment-backups/live-p; find . -name '*.part' -o -name '.restore*'".into()).await, "");
    backup::delete(&session, &project.id, "old", "legacy", &file("old")).await.unwrap();
    assert!(backup::restore(&session, &project, "old", "legacy", &file("old")).await.unwrap_err().contains("no longer"));
    drop(Busy::start(&project.id).unwrap());

    // The background look at the same server.
    let look = || async { read_problems(&session.execute_full(&look_command()).await.unwrap().stdout) };
    let (health, problems) = look().await;
    assert_eq!(health.containers, Some(7));
    assert!(health.host.unwrap().disk_capacity.unwrap() > 0 && !problems.contains_key("container:dbs-web-1"));
    sh("docker run -d --name crasher busybox:1.37 sh -c 'exit 3'; docker wait crasher".into()).await;
    assert_eq!(look().await.1.get("container:crasher").unwrap(), "crasher stopped (exit code 3)");

    // A saved command's exit status.
    let mut text = String::new();
    let status = session.execute_streaming_until("echo hi; echo no >&2; exit 4", |t| text.push_str(&t), CancellationToken::new()).await.unwrap();
    assert_eq!((status, text.replace('\r', "")), (Some(4), "hi\nno\n".to_string()));
    sh("docker rm crasher; cd ~/dbs && docker compose --env-file .env.panel down -v -t 1 2>&1; rm -rf ~/dbs ~/.deployment-backups/live-p".into()).await;
}

/// The server of `live_30`, and `PANEL_TEST_INNER_HOST`: a second one with the same user and key on
/// port 22, that only the first one can reach. Both with cron.
#[tokio::test]
#[ignore]
async fn live_33_goes_through_a_jump_server_and_copies_backups() {
    use crate::backup::copies::Place;
    use crate::backup::service::{self as backup};
    use crate::cron::service as cron;
    use crate::server::{files, service};

    let var = |name: &str| std::env::var(format!("PANEL_TEST_{name}"));
    let (Ok(port), Ok(key), Ok(user), Ok(inner)) = (var("DOCKER_SSH_PORT"), var("DOCKER_SSH_KEY"), var("DOCKER_SSH_USER"), var("INNER_HOST")) else {
        println!("PANEL_TEST_DOCKER_SSH_* or PANEL_TEST_INNER_HOST not set: skipped");
        return;
    };
    let pool = pool().await;
    let key = std::fs::read(key).unwrap();
    for (id, host, port, jump) in [("live-out", "127.0.0.1", port.parse::<i32>().unwrap(), None), ("live-in", inner.as_str(), 22, Some("live-out"))] {
        sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, jump_server_id, created_at) VALUES (?1, ?1, ?2, ?3, ?4, 'key', ?5, ?6, '')")
            .bind(id).bind(host).bind(port).bind(&user).bind(&key).bind(jump).execute(&pool).await.unwrap();
    }
    service::init(pool.clone());
    let outer = service::ssh_session_long_lived(&service::find(&pool, "live-out").await.unwrap()).await.unwrap();
    let behind = service::find(&pool, "live-in").await.unwrap();
    let inside = service::ssh_session_long_lived(&behind).await.unwrap();
    let name = |s: &str| s.trim().to_string();
    assert_ne!(name(&outer.execute("hostname").await.unwrap()), name(&inside.execute("hostname").await.unwrap()));

    // A terminal outlives the session it was opened from, also through a jump server.
    let mut pty = service::ssh_session_long_lived(&behind).await.unwrap().start_pty_shell(80, 24).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    pty.write(b"echo in-$((40+2))\n").await.unwrap();
    let (mut seen, mut buf) = (String::new(), [0u8; 4096]);
    for _ in 0..300 {
        let n = pty.read(&mut buf).await.unwrap();
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(seen.contains("in-42"), "{seen}");

    // Cron: only the line that is changed changes.
    let conn = service::ssh_connect(&behind).await.unwrap();
    conn.execute("crontab -r 2>/dev/null; true").await.unwrap();
    assert!(cron::list(&conn).await.unwrap().is_empty());
    let table = "# keep me\nPATH=/usr/bin:/bin\n\n0 3 * * * echo 'a  b' 50%\n@daily /srv/x one two three four five\n";
    assert_eq!(conn.execute_with_input("crontab -", table.as_bytes()).await.unwrap().status, 0);
    let jobs = cron::add(&conn, "*/5 * * * *", "/srv/ping").await.unwrap();
    assert_eq!(jobs.len(), 3);
    cron::toggle(&conn, jobs[0].id).await.unwrap();
    cron::delete(&conn, jobs[1].id).await.unwrap();
    assert_eq!(conn.execute("crontab -l").await.unwrap(), "# keep me\nPATH=/usr/bin:/bin\n\n#DISABLED# 0 3 * * * echo 'a  b' 50%\n*/5 * * * * /srv/ping\n");
    conn.execute("crontab -r").await.unwrap();

    // Files.
    inside.execute("rm -rf /tmp/live-files; mkdir -p /tmp/live-files/full; cd /tmp/live-files; echo x > full/a; ln -s full link; ln -s nowhere broken").await.unwrap();
    let sftp = inside.open_sftp().await.unwrap();
    let at = |name: &str| format!("/tmp/live-files/{name}");
    files::make_folder(&sftp, &at(""), "new").await.unwrap();
    assert!(files::make_folder(&sftp, &at(""), "new").await.unwrap_err().contains("already exists"));
    files::rename(&sftp, &at("new"), "a b").await.unwrap();
    assert!(files::rename(&sftp, &at("a b"), "full").await.unwrap_err().contains("already exists"));
    assert!(files::rename(&sftp, &at("a b"), "broken").await.is_err());
    assert!(files::remove(&sftp, &at("full")).await.unwrap_err().contains("not empty"));
    for gone in ["a b", "link", "broken"] {
        files::remove(&sftp, &at(gone)).await.unwrap();
    }
    assert_eq!(name(&inside.execute("cd /tmp/live-files; find . -type f; ls").await.unwrap()), "./full/a\nfull");

    // A command that stops reading must not leave the sender waiting.
    let mut endless = tokio::io::repeat(7);
    let stopped = tokio::time::timeout(Duration::from_secs(20), outer.execute_from("head -c 1000 >/dev/null; echo 'disk full' >&2; exit 1", &mut endless)).await;
    assert_eq!(stopped.expect("it hangs").unwrap_err().to_string(), "disk full");

    // Copies: 20 MB, so that it is more than any window or buffer on the way.
    let make = "rm -rf ~/.deployment-backups/live-c; mkdir -p ~/.deployment-backups/live-c/db/shop; cd ~/.deployment-backups/live-c/db/shop";
    outer.execute(&format!("{make}; head -c 20000000 /dev/urandom > 20261226T030000000Z-schedule.dump; echo m > 20261225T030000000Z-manual.dump; echo d > 20261224T030000000Z-deploy.dump")).await.unwrap();
    inside.execute("rm -rf ~/.deployment-backups/live-c").await.unwrap();
    let sum = "cd ~/.deployment-backups/live-c/db/shop && sha256sum *Z-schedule.dump";
    let wanted = outer.execute(sum).await.unwrap();
    let root = std::env::temp_dir().join(format!("live-copies-{}", uuid::Uuid::new_v4()));
    for place in [Place::Remote(service::ssh_session_long_lived(&behind).await.unwrap()), Place::Local(root.clone())] {
        assert_eq!(place.sync(&outer, "live-c").await.unwrap(), 2);
        assert_eq!(place.sync(&outer, "live-c").await.unwrap(), 0);
        let copies = place.list("live-c").await.unwrap();
        assert_eq!(copies.iter().map(|b| b.reason.as_str()).collect::<Vec<_>>(), vec!["schedule", "manual"]);
        // The server loses it, and gets it back from the copy.
        outer.execute("rm ~/.deployment-backups/live-c/db/shop/*-schedule.dump").await.unwrap();
        place.bring_back(&outer, "live-c", &copies[0]).await.unwrap();
        assert_eq!(outer.execute(sum).await.unwrap(), wanted);
        // A copy that is cut off is not taken for one.
        let mut wrong = copies[0].clone();
        wrong.bytes += 1;
        assert!(place.bring_back(&outer, "live-c", &wrong).await.unwrap_err().contains("not complete"));
        assert_eq!(outer.execute(sum).await.unwrap(), wanted);
        place.delete("live-c", "db", "shop", &copies[1].file).await.unwrap();
        assert_eq!(place.list("live-c").await.unwrap().len(), 1);
    }
    assert_eq!(inside.execute(sum).await.unwrap(), wanted);
    assert_eq!(name(&inside.execute("stat -c %a ~/.deployment-backups/live-c/db/shop/*").await.unwrap()), "600");
    assert_eq!(backup::list(&outer, "live-c").await.unwrap().len(), 3);
    std::fs::remove_dir_all(root).unwrap();
    for session in [&outer, &inside] {
        session.execute("rm -rf ~/.deployment-backups/live-c /tmp/live-files").await.unwrap();
    }
}

/// Needs the internet.
#[tokio::test]
#[ignore]
async fn live_32_reads_certificates_even_expired_ones() {
    use crate::expiry::site::validity;
    let now = chrono::Utc::now();
    let (from, until) = validity("example.com", 443).await.unwrap();
    assert!(from < now && until > now);
    assert!(validity("expired.badssl.com", 443).await.unwrap().1 < now);
    assert!(validity("127.0.0.1", 9).await.is_err());
}

/// The key server of `live_30`, as a row of a fresh database.
pub async fn docker_server(pool: &crate::db::DbPool) -> Option<crate::server::Server> {
    let var = |name: &str| std::env::var(format!("PANEL_TEST_DOCKER_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user)) = (var("PORT"), var("KEY"), var("USER")) else {
        println!("PANEL_TEST_DOCKER_SSH_* not set: skipped");
        return None;
    };
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('live-docker', 'docker', '127.0.0.1', ?, ?, 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(user)
        .bind(std::fs::read(key).unwrap())
        .execute(pool)
        .await
        .unwrap();
    Some(crate::server::service::find(pool, "live-docker").await.unwrap())
}

/// Same server as `live_30`. A bad commit must never take the site down.
#[tokio::test]
#[ignore]
async fn live_34_a_failed_deploy_leaves_the_old_version_running() {
    use crate::deployment::{preview, service as deploy};
    use crate::project::model::Project;
    use crate::server::service;
    use std::collections::BTreeMap;

    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let conn = service::ssh_connect(&server).await.unwrap();
    let sh = |command: &str| {
        let (conn, command) = (&conn, command.to_string());
        async move {
            let output = conn.execute_full(&command).await.unwrap();
            assert_eq!(output.status, 0, "{command}\n{}\n{}", output.stdout, output.stderr);
            output.stdout.trim().to_string()
        }
    };
    sh(r#"set -e; cd; [ ! -d roll ] || (cd roll && docker compose down -t 1 -v); rm -rf roll roll-origin
git init -q -b main roll-origin; cd roll-origin
printf 'FROM alpine:3.20\nCOPY run.sh /run.sh\nCMD ["sh", "/run.sh"]\n' > Dockerfile
printf 'echo version one; trap exit TERM; while :; do sleep 1; done\n' > run.sh
printf 'services:\n  web:\n    build: .\n    init: true\n    restart: always\n    environment: { MODE: "${MODE:-none}" }\n' > compose.yml
git add -A; git commit -qm 'version one'; cd; git clone -q roll-origin roll"#).await;
    let project = Project {
        id: "p".into(),
        server_id: server.id.clone(),
        name: "roll".into(),
        repo_url: Some("origin".into()),
        branch: "main".into(),
        deploy_path: sh("cd ~/roll && pwd").await,
        compose_file: "compose.yml".into(),
        pre_deploy: None,
        post_deploy: None,
        auto_deploy: false,
        discovered: false,
        environment: None,
        backup_before_deploy: false,
        backup_schedule: None,
        backup_hour: 3,
        backup_copy_to: None,
        deployed_by: "app".into(),
        only_when_ci_passed: false,
        created_at: String::new(),
    };
    let deploy = |mode: &'static str| {
        let (conn, project) = (&conn, &project);
        async move {
            crate::deployment::rollout::keep_variables(conn, project).await.unwrap();
            deploy::write_variables(conn, project, &BTreeMap::from([("MODE".to_string(), mode.to_string())])).await.unwrap();
            let (mut deployed, mut log) = (None, Vec::new());
            let result = deploy::roll_out(conn, project, None, true, &mut deployed, &mut |line| log.push(line)).await;
            println!("--- {mode}: {result:?}\n{}", log.join("\n"));
            (result, deployed, log.join("\n"))
        }
    };
    let state = || sh("cd ~/roll && docker compose ps -q web && docker compose logs --no-log-prefix web && docker compose exec -T web printenv MODE && git log -1 --format=%s");
    let commit = |change: &str, name: &str| sh(&format!("cd ~/roll-origin && {change} && git add -A && git commit -qm '{name}'"));

    let (result, first, _) = deploy("good").await;
    result.unwrap();
    let running = state().await;
    assert!(running.ends_with("version one\ngood\nversion one"), "{running}");

    // The build fails: the running container is the very same one.
    commit("cp Dockerfile keep && echo 'RUN false' >> Dockerfile", "broken build").await;
    let seen = preview::preview(&conn, &project).await.unwrap();
    assert_eq!(seen.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), vec!["broken build"]);
    assert_eq!(seen.files.len(), 2);
    let (result, _, _) = deploy("bad").await;
    assert!(result.unwrap_err().contains("were not touched"));
    assert_eq!(state().await, running);

    // It builds but does not stay up: back to the old image, code and variables.
    commit("mv keep Dockerfile && echo 'echo it broke; exit 3' > run.sh", "crashes").await;
    let (result, deployed, log) = deploy("bad").await;
    assert!(result.unwrap_err().ends_with("The old version runs again."));
    assert_ne!(deployed, first);
    assert!(log.contains("it broke"));
    assert!(state().await.ends_with("version one\ngood\nversion one"));

    // Unhealthy counts as well.
    commit(r#"printf 'echo sick; while :; do sleep 1; done\n' > run.sh && printf 'HEALTHCHECK --interval=1s --retries=2 CMD false\n' >> Dockerfile"#, "sick").await;
    let (result, _, _) = deploy("bad").await;
    assert!(result.unwrap_err().contains("web is unhealthy"));
    assert!(state().await.ends_with("version one\ngood\nversion one"));

    // The next good one goes out, and an edit on the server is told before it is lost.
    commit(r#"sed -i /HEALTH/d Dockerfile && printf 'echo version two; trap exit TERM; while :; do sleep 1; done\n' > run.sh"#, "version two").await;
    sh("echo '# edited' >> ~/roll/run.sh").await;
    assert_eq!(preview::preview(&conn, &project).await.unwrap().overwritten, vec!["run.sh"]);
    deploy("new").await.0.unwrap();
    assert!(state().await.ends_with("version two\nnew\nversion two"));
    assert_eq!(sh("cd ~/roll && ls .env.panel.before 2>/dev/null || echo gone").await, "gone");
    sh("cd ~/roll && docker compose down -t 1").await;
}

/// Same server. What reads must work on a real one; keys are added and removed again.
#[tokio::test]
#[ignore]
async fn live_35_looks_after_a_server() {
    use crate::server::images::{self, CleanUp};
    use crate::server::{logs, security, service, sign_ins, ssh_keys};

    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let conn = service::ssh_connect(&server).await.unwrap();
    let sh = |command: &str| {
        let (conn, command) = (&conn, command.to_string());
        async move {
            let output = conn.execute_full(&command).await.unwrap();
            assert_eq!(output.status, 0, "{command}\n{}", output.stderr);
            output.stdout
        }
    };
    sh("docker rm -f care-a care-b >/dev/null 2>&1; docker run -d --name care-a -p 6379:6379 alpine:3.20 sh -c \"echo 'it'\\''s a Needle'; echo hay; exec nc -lk -p 6379\" && docker run -d --name care-b alpine:3.20 sh -c 'echo needle two >&2; sleep 600'; sleep 1").await;

    let found = logs::search(&session, "'s a needle", 60).await.unwrap();
    assert_eq!(found.hits.iter().map(|h| (h.container.as_str(), h.line.as_str())).collect::<Vec<_>>(), vec![("care-a", "it's a Needle")]);
    assert_eq!(logs::search(&session, "needle", 60).await.unwrap().hits.len(), 2);
    assert!(logs::search(&session, "$(touch /tmp/oops)", 60).await.unwrap().hits.is_empty());
    sh("[ ! -e /tmp/oops ]").await;

    let findings = security::check(&session, &server).await.unwrap();
    println!("{findings:#?}");
    let of = |title: &str| findings.iter().find(|f| f.title == title).unwrap_or_else(|| panic!("{title}"));
    assert_eq!(of("Sign-in as root").level, security::Level::Bad);
    // Not published to this computer, so something is in front of it.
    assert_eq!(of("Redis is closed off").level, security::Level::Fine);

    let seen = sign_ins::load(&pool, &session, &server.id).await.unwrap();
    println!("{seen:#?}");
    assert!(seen.accepted.iter().any(|s| s.user == "root" && s.method == "publickey"));

    let before = ssh_keys::read(&session).await.unwrap();
    let more = format!("{before}{}\n", ssh_keys::tests::BOB);
    ssh_keys::write(&session, &before, &more).await.unwrap();
    assert_eq!(ssh_keys::read(&session).await.unwrap(), more);
    // Made from an old state of the file: refused.
    assert!(ssh_keys::write(&session, &before, &before).await.unwrap_err().contains("not changed"));
    ssh_keys::write(&session, &more, &before).await.unwrap();
    assert_eq!(sh("stat -c %a ~/.ssh/authorized_keys; ls ~/.ssh").await, "600\nauthorized_keys\n");
    service::ssh_connect(&server).await.unwrap();

    sh("printf 'FROM alpine:3.20\\nRUN echo old > /x\\n' | docker build -q -t care-old - && docker tag care-old care-old:kept").await;
    let space = images::space(&session).await.unwrap();
    assert!(space.unused.iter().any(|i| i.name.as_deref() == Some("care-old:kept")), "{space:#?}");
    assert!(!space.unused.iter().any(|i| i.name.as_deref() == Some("alpine:3.20")));
    println!("freed {}", images::clean(&session, CleanUp::Leftovers).await.unwrap());
    sh("docker image inspect care-old:kept").await;
    println!("freed {}", images::clean(&session, CleanUp::Unused).await.unwrap());
    println!("freed {}", images::clean(&session, CleanUp::Cache).await.unwrap());
    assert!(!images::space(&session).await.unwrap().unused.iter().any(|i| i.name.is_some()));
    sh("docker rm -f care-a care-b").await;
}

/// Same server. Downloads the scanner, so it needs the internet and some minutes.
#[tokio::test]
#[ignore]
async fn live_36_scans_images_and_leaves_nothing() {
    use crate::server::{images, service};
    use tokio_util::sync::CancellationToken;

    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let conn = service::ssh_connect(&server).await.unwrap();
    conn.execute("docker rm -f scan-me >/dev/null 2>&1; docker run -d --name scan-me nginx:1.21-alpine").await.unwrap();
    let left = "docker volume ls -q | grep panel-scan; docker ps -a --format '{{.Names}}' | grep panel-scan; docker image ls | grep trivy; true";

    let mut said = Vec::new();
    let scans = images::scan(&session, &images::Source::Containers, CancellationToken::new(), |text| said.push(text)).await.unwrap();
    println!("{said:?}");
    let nginx = scans.iter().find(|s| s.image == "nginx:1.21-alpine").expect("the image");
    assert_eq!(nginx.error, None);
    assert!(nginx.vulnerabilities.iter().any(|v| v.severity == "CRITICAL" && v.package == "curl" && !v.fixed.is_empty()), "{nginx:#?}");
    assert_eq!(conn.execute(left).await.unwrap(), "");

    // Stopped halfway, it cleans up as well.
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let stopped = images::scan(&session, &images::Source::Containers, cancel, move |_| stop.cancel()).await;
    assert_eq!(stopped.unwrap_err(), "Stopped");
    for _ in 0..30 {
        if conn.execute(left).await.unwrap().is_empty() {
            conn.execute("docker rm -f scan-me").await.unwrap();
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    panic!("left behind: {}", conn.execute(left).await.unwrap());
}

/// PANEL_TEST_UBUNTU_SSH_PORT and PANEL_TEST_UBUNTU_SSH_KEY: an Ubuntu server without Docker, for root.
#[tokio::test]
#[ignore]
async fn live_37_reads_the_security_of_an_ubuntu_server() {
    use crate::server::{security, service, sign_ins};

    let var = |name: &str| std::env::var(format!("PANEL_TEST_UBUNTU_SSH_{name}"));
    let (Ok(port), Ok(key)) = (var("PORT"), var("KEY")) else {
        println!("PANEL_TEST_UBUNTU_SSH_* not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('u', 'ubuntu', '127.0.0.1', ?, 'root', 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let server = service::find(&pool, "u").await.unwrap();
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let findings = security::check(&session, &server).await.unwrap();
    println!("{findings:#?}");
    for title in ["System updates", "Sign-in as root", "Open ports"] {
        assert_ne!(findings.iter().find(|f| f.title == title).unwrap().level, security::Level::Unknown, "{title}");
    }
    let seen = sign_ins::load(&pool, &session, "u").await.unwrap();
    println!("{seen:#?}");
    assert!(seen.accepted.iter().any(|s| s.user == "root"));
}
