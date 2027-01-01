//! Everything that changes something in a cluster. These share the namespace `panel-test`: the
//! first test makes it and the last removes it, so they stay together and run in order.

use super::*;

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
          image: busybox:1.37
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

    // The first deploy makes the namespace itself: no lock, and no error either.
    assert!(lease::acquire_if_possible(&client, "panel-test-not-there", "panel-deploy", "panel:alice").await.unwrap().is_none());
    let guard = lease::acquire_if_possible(&client, TEST_NAMESPACE, "panel-deploy", "panel:alice").await.unwrap().unwrap();
    let refused = lease::acquire_if_possible(&client, TEST_NAMESPACE, "panel-deploy", "ci:run-42").await.err().expect("a held lock must still refuse");
    assert!(refused.contains("panel:alice"), "{refused}");
    guard.release().await;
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
    use crate::pipeline::runner::Part;
    use crate::pipeline::{executor::Executor, repository, run, versions};
    use std::sync::atomic::AtomicBool;

    let repo = scratch_repo();
    let pool = pool().await;
    crate::pipeline::repository::migrate(&pool).await.unwrap();
    let mut cluster = cluster();
    cluster.repo_path = Some(repo.to_string_lossy().to_string());
    crate::cluster::repository::save(&pool, &cluster).await.unwrap();
    let clusters = Arc::new(ClusterManager::default());

    let loaded = crate::profile::load(&pool, &cluster, None).await.unwrap();
    let list = versions::list(&Executor::Local(Default::default()), cluster.repo_path.as_deref().unwrap(), loaded.profile.versions.as_ref().unwrap())
        .await
        .unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].current && list[0].subject.contains("second"));
    let (bad, good) = (list[0].id.clone(), list[1].id.clone());

    let start = |version: String, kind: &str, part: Part<'static>| {
        let (pool, clusters, kind) = (pool.clone(), clusters.clone(), kind.to_string());
        async move {
            let mut prepared = run::prepare(&pool, "live", &version, part).await.unwrap();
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
            let outcome = run::run(pool.clone(), clusters, emitter, prepared, run.clone(), Arc::new(AtomicBool::new(false))).await;
            (outcome, repository::detail(&pool, &run.id).await.unwrap(), collector)
        }
    };
    let statuses = |detail: &crate::pipeline::model::RunDetail| {
        detail.steps.iter().map(|s| format!("{}={}", s.step_id, s.status)).collect::<Vec<_>>().join(" ")
    };

    // The older commit: its own profile (step two passes) and its own files (marker v1).
    let (outcome, detail, collector) = start(good.clone(), "rollback", Part::Whole).await;
    assert_eq!(outcome.error, None);
    assert_eq!(statuses(&detail), "checkout=success one=success two=success three=success");
    let one = detail.steps[1].log.clone().unwrap();
    assert_eq!(one, format!("stage=test sha={good}\nv1"));
    let lines = collector.named(&format!("pipeline:{}", detail.run.id));
    assert!(lines.iter().any(|e| e["line"] == "three"));

    // The newer commit fails in step two: the rest is skipped, the lock is given back.
    let (outcome, detail, _) = start(bad.clone(), "deploy", Part::Whole).await;
    assert_eq!(outcome.status, "failed");
    assert_eq!(outcome.error.as_deref(), Some("'two' failed: Command exited with status 4"));
    assert_eq!(statuses(&detail), "checkout=success one=success two=failed three=skipped");
    assert!(detail.steps[1].log.as_deref().unwrap().ends_with("v2"));
    assert!(detail.steps[2].log.as_deref().unwrap().starts_with("before\n"));
    let client = clusters.get(&pool, "live").await.unwrap().client.clone();
    assert_eq!(lease::status(&client, TEST_NAMESPACE, "scratch-deploy").await.unwrap(), None);

    // Going on takes the step that failed and those after it, and only on the same version.
    let (outcome, detail, _) = start(bad.clone(), "deploy", Part::From("three")).await;
    assert_eq!((outcome.status, statuses(&detail).as_str()), ("success", "three=success"));
    let (outcome, detail, _) = start(good.clone(), "deploy", Part::From("two")).await;
    assert_eq!((outcome.status, statuses(&detail).as_str()), ("failed", "two=failed three=skipped"));
    assert!(detail.steps[0].log.as_deref().unwrap().contains("no longer on the version"));
    assert_eq!(lease::status(&client, TEST_NAMESPACE, "scratch-deploy").await.unwrap(), None);

    // Databases are backed up first. One that cannot be read stops the deploy before it starts.
    let (outcome, detail, _) = start(good.clone(), "with-backup", Part::Whole).await;
    assert_eq!(outcome.error, None);
    assert_eq!(statuses(&detail), "panel-backup=success checkout=success one=success two=success three=success");
    let pods = kube::Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client.clone(), TEST_NAMESPACE);
    let closed = serde_json::json!({ "metadata": { "name": "closed-cache" }, "spec": { "terminationGracePeriodSeconds": 1, "containers": [{ "name": "main", "image": "redis:8",
        "command": ["sh", "-c", "P=x; exec redis-server --requirepass \"$P$P\""] }] } });
    pods.create(&Default::default(), &serde_json::from_value(closed).unwrap()).await.unwrap();
    until("the closed Redis runs", || async { pods.get("closed-cache").await.is_ok_and(|p| crate::k8s::snapshot::pod_status(&p).1) }).await;
    let (outcome, detail, _) = start(bad.clone(), "with-backup", Part::Whole).await;
    pods.delete("closed-cache", &Default::default()).await.unwrap();
    assert!(outcome.error.unwrap().contains("nothing was deployed"));
    assert_eq!(statuses(&detail), "panel-backup=failed checkout=skipped one=skipped two=skipped three=skipped");
    assert!(detail.steps[0].log.as_deref().unwrap().contains("REDIS_PASSWORD"), "{:?}", detail.steps[0].log);
    assert_eq!(lease::status(&client, TEST_NAMESPACE, "scratch-deploy").await.unwrap(), None);
    // The rest of the test goes on from the newer commit.
    start(bad.clone(), "deploy", Part::Whole).await;

    // One step again, on what is checked out.
    let (outcome, detail, _) = start(bad.clone(), "step", Part::Only("one")).await;
    assert_eq!(outcome.status, "success");
    assert_eq!(statuses(&detail), "one=success");

    // A changed tracked file stops the checkout before it moves anything.
    std::fs::write(repo.join("marker.txt"), "edited by hand\n").unwrap();
    let (outcome, detail, _) = start(good.clone(), "deploy", Part::Whole).await;
    assert_eq!(outcome.status, "failed");
    assert!(detail.steps[0].log.as_deref().unwrap().contains("uncommitted changes"));
    assert_eq!(std::fs::read_to_string(repo.join("marker.txt")).unwrap(), "edited by hand\n");
    std::fs::write(repo.join("marker.txt"), "v2\n").unwrap();

    // Someone else deploying: the run does not start a single step.
    let held = lease::acquire(&client, TEST_NAMESPACE, "scratch-deploy", "ci:run-7").await.unwrap();
    let (outcome, detail, _) = start(good, "deploy", Part::Whole).await;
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
