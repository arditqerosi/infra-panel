use super::*;
use crate::live_tests;
use k8s_openapi::api::batch::v1::CronJob;
use k8s_openapi::api::core::v1::{Namespace, Pod};
use kube::api::{DeleteParams, PostParams};
use std::sync::Arc;
use std::time::Duration;

/// Three things of one step: search in logs, back to a version, pause a schedule. As the
/// account of PANEL_TEST_PANEL_KUBECONFIG, with the rights of deploy/panel-rbac.yaml.
#[tokio::test]
#[ignore]
async fn live_44_searches_logs_goes_back_and_pauses_a_schedule() {
    let Ok(path) = std::env::var("PANEL_TEST_PANEL_KUBECONFIG") else { return };
    const NS: &str = "panel-back";
    let pool = live_tests::pool().await;
    let admin = live_tests::conn().await;
    let cluster = crate::cluster::model::Cluster { kubeconfig_path: Some(path), context: None, ..live_tests::cluster() };
    let panel = crate::cluster::service::connect_once(&pool, cluster).await.unwrap();
    let (all, post) = (Api::<Namespace>::all(admin.client.clone()), PostParams::default());
    all.create(&post, &serde_json::from_value(json!({ "metadata": { "name": NS } })).unwrap()).await.unwrap();
    let deployments = Api::<Deployment>::namespaced(admin.client.clone(), NS);
    // The first version ends once with an error, so it has a log from before a restart.
    let make = |word: &str, extra: serde_json::Value| -> Deployment {
        serde_json::from_value(json!({ "metadata": { "name": "web" }, "spec": { "replicas": 1, "selector": { "matchLabels": { "app": "web" } }, "template": {
            "metadata": { "labels": { "app": "web" }, "annotations": extra },
            "spec": { "terminationGracePeriodSeconds": 0, "volumes": [{ "name": "v", "emptyDir": {} }], "containers": [{ "name": "main", "image": "busybox:1.37", "volumeMounts": [{ "name": "v", "mountPath": "/v" }],
                "command": ["sh", "-c", format!("[ -e /v/x ] || {{ touch /v/x; echo 'Fatal TIMEOUT {word}'; exit 1; }}; for i in $(seq 250); do echo \"timeout {word} $i\"; done; echo quiet; sleep 900")] }] } } } }))
        .unwrap()
    };
    deployments.create(&post, &make("one", json!({}))).await.unwrap();
    let pods = Api::<Pod>::namespaced(panel.client.clone(), NS);
    let ready = |word: &'static str| {
        let pods = pods.clone();
        async move {
            for _ in 0..60 {
                let list = pods.list(&ListParams::default().labels("app=web")).await.unwrap().items;
                let running = |p: &Pod| crate::k8s::snapshot::pod_status(p).1 && serde_json::to_string(&p.spec).unwrap().contains(word);
                if list.len() == 1 && list.iter().all(running) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    return list.into_iter().map(Arc::new).collect::<Vec<_>>();
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            panic!("web does not run with {word}")
        }
    };
    let found = ready("one").await;
    let hits = crate::k8s::log_search::search(&panel.client, &found, None, " TimeOut ", 60).await.unwrap();
    assert_eq!((hits.containers, hits.hits.len(), hits.cut.len(), hits.unread.len()), (1, 201, 1, 0));
    assert_eq!((hits.hits[0].line.as_str(), hits.hits[200].line.as_str()), ("timeout one 250", "Fatal TIMEOUT one"));
    let none = crate::k8s::log_search::search(&panel.client, &found, Some(&["other".into()]), "timeout", 60).await.unwrap();
    assert_eq!(none.containers, 0);

    deployments.replace("web", &post, &{ let mut next = make("two", json!({ "added": "later" })); next.metadata.resource_version = None; next }).await.unwrap();
    ready("two").await;
    let versions = list(&panel.client, NS, "web").await.unwrap();
    assert_eq!(versions.iter().map(|v| (v.number, v.current)).collect::<Vec<_>>(), [(2, true), (1, false)]);
    assert_eq!(versions[1].images, ["busybox:1.37"]);
    assert!(go_back(&panel.client, NS, "web", 2).await.unwrap_err().contains("runs now"));
    assert!(go_back(&panel.client, NS, "web", 9).await.unwrap_err().contains("no longer has"));
    go_back(&panel.client, NS, "web", 1).await.unwrap();
    ready("one").await;
    // Whole: what was added since is gone, and it is the newest version now.
    let template = deployments.get("web").await.unwrap().spec.template.metadata.unwrap();
    assert!(!template.annotations.unwrap_or_default().contains_key("added"));
    assert_eq!(list(&panel.client, NS, "web").await.unwrap().iter().map(|v| v.number).collect::<Vec<_>>(), [3, 2]);

    let crons = Api::<CronJob>::namespaced(admin.client.clone(), NS);
    let cron = json!({ "metadata": { "name": "nightly" }, "spec": { "schedule": "0 3 * * *", "jobTemplate": { "spec": { "template": { "spec": { "restartPolicy": "Never", "containers": [{ "name": "c", "image": "busybox:1.37" }] } } } } } });
    crons.create(&post, &serde_json::from_value(cron).unwrap()).await.unwrap();
    for suspend in [true, false] {
        crate::k8s::actions::suspend_cronjob(&panel.client, NS, "nightly", suspend).await.unwrap();
        assert_eq!(crons.get("nightly").await.unwrap().spec.suspend, Some(suspend));
    }
    all.delete(NS, &DeleteParams::default()).await.unwrap();
}
