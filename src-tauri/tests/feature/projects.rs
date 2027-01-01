use super::*;
use crate::cluster::repository;
use crate::cluster::service::ClusterManager;
use crate::pipeline::model::PipelineRun;
use crate::pipeline::run;
use std::sync::atomic::AtomicBool;

/// Two projects of one cluster are deployed at the same time, each with its own repository, lock
/// and history. PANEL_TEST_PROJECTS = `namespace=repository,namespace=repository`; PATH and the
/// environment must hold what the steps of these repositories need.
#[tokio::test]
#[ignore]
async fn live_80_two_projects_of_one_cluster_deploy_at_the_same_time() {
    let Ok(projects) = std::env::var("PANEL_TEST_PROJECTS") else { return };
    let pool = pool().await;
    let owner = cluster();
    repository::save(&pool, &owner).await.unwrap();
    let clusters = Arc::new(ClusterManager::default());

    let mut runs = Vec::new();
    for (name, repo) in projects.split(',').map(|one| one.split_once('=').unwrap()) {
        let project = Cluster { id: name.into(), name: name.into(), namespaces: Some(name.into()), repo_path: Some(repo.into()), ..owner.clone() }.reached_like(&owner);
        repository::save(&pool, &project).await.unwrap();
        let version = String::from_utf8(std::process::Command::new("git").args(["-C", repo, "rev-parse", "HEAD"]).output().unwrap().stdout).unwrap().trim().to_string();
        let prepared = run::prepare(&pool, name, &version, crate::pipeline::runner::Part::Whole).await.unwrap();
        let run = PipelineRun { id: uuid::Uuid::new_v4().to_string(), cluster_id: name.into(), version, kind: "deploy".into(), status: "running".into(), started_at: String::new(), finished_at: None, error: None };
        sqlx::query("INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at) VALUES (?, ?, ?, 'deploy', 'running', '')")
            .bind(&run.id).bind(name).bind(&run.version).execute(&pool).await.unwrap();
        for (position, step) in prepared.steps.iter().enumerate() {
            sqlx::query("INSERT INTO pipeline_steps (run_id, step_id, position, name, status) VALUES (?, ?, ?, ?, 'pending')")
                .bind(&run.id).bind(&step.id).bind(position as i64).bind(&step.name).execute(&pool).await.unwrap();
        }
        let emitter: Emitter = Arc::new(Collector::default());
        let (id, work) = (run.id.clone(), run::run(pool.clone(), clusters.clone(), emitter, prepared, run, Arc::new(AtomicBool::new(false))));
        runs.push((name, tokio::spawn(async move { (work.await, id) })));
    }
    assert!(runs.len() > 1);
    let names: Vec<&str> = runs.iter().map(|(name, _)| *name).collect();
    for (name, run) in runs {
        let (outcome, id) = run.await.unwrap();
        for step in crate::pipeline::repository::detail(&pool, &id).await.unwrap().steps.iter().filter(|s| s.status == "failed") {
            println!("{name}, {}: {}", step.name, step.log.as_deref().unwrap_or_default());
        }
        assert_eq!((outcome.status, outcome.error), ("success", None), "{name}");
        assert_eq!(crate::pipeline::repository::list(&pool, name, 10, 0, "").await.unwrap().runs.len(), 1, "{name} has a history of its own");
    }

    for name in &names {
        let conn = clusters.get(&pool, name).await.unwrap();
        let shown = KubeRuntime { client: conn.client.clone(), namespaces: conn.cluster.namespace_list() }.workloads().await.unwrap();
        assert!(!shown.workloads.is_empty() && shown.workloads.iter().all(|w| w.namespace == *name), "{name} shows only its own");
        for alert in crate::monitoring::firing(&pool, &conn).await.unwrap().expect("its profile names the shared Alertmanager") {
            assert_eq!(alert.labels.get("namespace").map(String::as_str), Some(*name), "{}", alert.name);
        }
        println!("{name}: {} workloads", shown.workloads.len());
    }
}

/// Limits and the deploy key of a project. Run it twice: as admin, and with the panel's own account
/// that has `infra-panel-projects` bound, to prove that deploy/panel-rbac.yaml grants enough.
#[tokio::test]
#[ignore = "needs a throwaway cluster"]
async fn live_81_a_project_gets_limits_and_a_key_that_works_only_in_its_namespace() {
    use crate::cluster::sharing::commands::look;
    use crate::cluster::sharing::{key, limits};
    use k8s_openapi::api::core::v1::{ConfigMap, Namespace, Pod, ResourceQuota, Secret};
    use kube::api::{ListParams, PostParams};
    use kube::{Api, Client, Config};

    const GIB: i64 = 1024 * 1024 * 1024;
    let pool = pool().await;
    let owner = cluster();
    repository::save(&pool, &owner).await.unwrap();
    let project = Cluster { id: "live-project".into(), name: "live-project".into(), namespaces: Some(TEST_NAMESPACE.into()), ..owner.clone() }.reached_like(&owner);
    repository::save(&pool, &project).await.unwrap();
    let conn = connect_once(&pool, project.clone()).await.unwrap();

    let amounts = limits::Amounts { kept: Some(GIB / 8), most: Some(GIB / 2), pods: Some(3), storage: None };
    limits::set(&conn.client, TEST_NAMESPACE, &amounts).await.unwrap();
    limits::set(&conn.client, TEST_NAMESPACE, &amounts).await.unwrap();
    let found = look(&pool, &conn).await.unwrap();
    assert_eq!(found.errors, Vec::<String>::new());
    assert_eq!((found.namespaces[0].exists, found.namespaces[0].own), (true, Some(amounts)));
    assert!(found.capacity.unwrap().total > 0);

    let made = key::create(&conn.client, &project, 30).await.unwrap();
    key::remember(&conn.client, &project, &made.until).await.unwrap();
    assert_eq!(key::state(&conn.client, &project).await.unwrap().until, Some(made.until.clone()));
    let text = key::kubeconfig(&conn.api, &project, &made.token).unwrap();
    let file = kube::config::Kubeconfig::from_yaml(&text).unwrap();
    let deployer = Client::try_from(Config::from_custom_kubeconfig(file, &Default::default()).await.unwrap()).unwrap();

    // It deploys in its own namespace, inside the limits.
    let pods: Api<Pod> = Api::namespaced(deployer.clone(), TEST_NAMESPACE);
    let pod = |name: &str, extra: serde_json::Value| -> Pod {
        let mut container = serde_json::json!({ "name": "c", "image": "busybox", "command": ["true"] });
        container.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value(serde_json::json!({ "metadata": { "name": name }, "spec": { "containers": [container] } })).unwrap()
    };
    let dry = PostParams { dry_run: true, ..Default::default() };
    let small = pods.create(&dry, &pod("small", serde_json::json!({}))).await.unwrap();
    let given = small.spec.unwrap().containers[0].resources.clone().unwrap();
    assert_eq!((given.requests.unwrap()["memory"].0.as_str(), given.limits.unwrap()["memory"].0.as_str()), ("64Mi", "256Mi"));
    let refused = |result: kube::Result<()>, word: &str| match result {
        Err(kube::Error::Api(status)) => assert!(status.code == 403 && status.message.contains(word), "{status:?}"),
        other => panic!("should be refused: {other:?}"),
    };
    let big = pod("big", serde_json::json!({ "resources": { "limits": { "memory": "1Gi" } } }));
    refused(pods.create(&dry, &big).await.map(|_| ()), "exceeded quota");
    let takes_over = pod("root", serde_json::json!({ "securityContext": { "privileged": true } }));
    refused(pods.create(&dry, &takes_over).await.map(|_| ()), "PodSecurity");

    // Nothing outside, and not its own limits.
    refused(Api::<ConfigMap>::namespaced(deployer.clone(), "default").list(&ListParams::default()).await.map(|_| ()), "cannot list");
    refused(Api::<Secret>::all(deployer.clone()).list(&ListParams::default()).await.map(|_| ()), "cannot list");
    refused(Api::<ResourceQuota>::namespaced(deployer.clone(), TEST_NAMESPACE).delete(limits::NAME, &Default::default()).await.map(|_| ()), "cannot delete");
    refused(Api::<Namespace>::all(deployer.clone()).delete(TEST_NAMESPACE, &Default::default()).await.map(|_| ()), "cannot delete");

    // The same project in another person's app: it sees the key, and does not hide it with its own.
    let other = Cluster { id: "another".into(), ..project.clone() };
    assert!(key::state(&conn.client, &other).await.unwrap().until.is_some());
    assert!(key::create(&conn.client, &other, 30).await.err().unwrap().contains("End all keys first"));

    key::end_all(&conn.client, &other).await.unwrap();
    assert_eq!(key::state(&conn.client, &project).await.unwrap().until, None);
    let mut answer = pods.list(&ListParams::default()).await;
    // The API server remembers a key for a few seconds.
    for _ in 0..20 {
        if answer.is_err() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        answer = pods.list(&ListParams::default()).await;
    }
    assert!(answer.is_err(), "the ended key still works");

    // Only with the panel's own account: no key for any other account.
    if std::env::var("PANEL_TEST_LIMITED").is_ok() {
        let theirs: Api<k8s_openapi::api::core::v1::ServiceAccount> = Api::namespaced(conn.client.clone(), "kube-system");
        refused(theirs.create_token_request("default", &PostParams::default(), &Default::default()).await.map(|_| ()), "cannot create");
        refused(theirs.delete("default", &Default::default()).await.map(|_| ()), "cannot delete");
    }

    limits::remove(&conn.client, TEST_NAMESPACE).await.unwrap();
    limits::remove(&conn.client, TEST_NAMESPACE).await.unwrap();
    assert_eq!(look(&pool, &conn).await.unwrap().namespaces[0].own, None);
}
