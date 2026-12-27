use super::*;
use crate::live_tests;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::Namespace;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use kube::api::DeleteParams;

/// Needs a second node, whose name is in PANEL_TEST_SECOND_NODE. As the panel's own account
/// with infra-panel-nodes granted.
#[tokio::test]
#[ignore]
async fn live_45_drains_a_node_and_respects_a_budget() {
    let (Ok(path), Ok(node)) = (std::env::var("PANEL_TEST_PANEL_KUBECONFIG"), std::env::var("PANEL_TEST_SECOND_NODE")) else { return };
    const NS: &str = "panel-drain";
    let pool = live_tests::pool().await;
    let admin = live_tests::conn().await.client.clone();
    let cluster = crate::cluster::model::Cluster { kubeconfig_path: Some(path), context: None, ..live_tests::cluster() };
    let panel = crate::cluster::service::connect_once(&pool, cluster).await.unwrap().client_once.clone();
    let (all, post) = (Api::<Namespace>::all(admin.clone()), PostParams::default());
    all.create(&post, &serde_json::from_value(json!({ "metadata": { "name": NS } })).unwrap()).await.unwrap();
    let spec = |volumes: serde_json::Value| json!({ "terminationGracePeriodSeconds": 0, "volumes": volumes, "containers": [{ "name": "main", "image": "busybox:1.37", "command": ["sleep", "900"] }] });
    let pinned = |mut spec: serde_json::Value| { spec["nodeName"] = json!(node); spec };
    let deployments = Api::<Deployment>::namespaced(admin.clone(), NS);
    // Preferred, so that they start on the second node and may leave it.
    let prefers = json!({ "nodeAffinity": { "preferredDuringSchedulingIgnoredDuringExecution": [{ "weight": 100, "preference": { "matchExpressions": [{ "key": "kubernetes.io/hostname", "operator": "In", "values": [node] }] } }] } });
    for (name, volumes) in [("free", json!([{ "name": "cache", "emptyDir": {} }])), ("guarded", json!([]))] {
        let mut spec = spec(volumes);
        spec["affinity"] = prefers.clone();
        let deployment = json!({ "metadata": { "name": name }, "spec": { "selector": { "matchLabels": { "app": name } }, "template": { "metadata": { "labels": { "app": name } }, "spec": spec } } });
        deployments.create(&post, &serde_json::from_value(deployment).unwrap()).await.unwrap();
    }
    let budgets = Api::<PodDisruptionBudget>::namespaced(admin.clone(), NS);
    budgets.create(&post, &serde_json::from_value(json!({ "metadata": { "name": "guarded" }, "spec": { "minAvailable": 1, "selector": { "matchLabels": { "app": "guarded" } } } })).unwrap()).await.unwrap();
    let pods = Api::<Pod>::namespaced(admin.clone(), NS);
    pods.create(&post, &serde_json::from_value(json!({ "metadata": { "name": "alone" }, "spec": pinned(spec(json!([]))) })).unwrap()).await.unwrap();
    let settled = || async { pods.list(&Default::default()).await.is_ok_and(|l| l.items.len() == 3 && l.items.iter().all(|p| crate::k8s::snapshot::pod_status(p).1 && p.spec.as_ref().unwrap().node_name.as_deref() == Some(&node))) };
    for _ in 0..60 {
        if settled().await && budgets.get("guarded").await.unwrap().status.is_some_and(|s| s.current_healthy == Some(1)) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(settled().await);

    let found = plan(&panel, &node).await.unwrap();
    let ours = |list: &[String]| list.iter().filter_map(|n| n.strip_prefix("panel-drain/")).map(|n| n.split('-').next().unwrap().to_string()).collect::<Vec<_>>();
    let mut moves = ours(&found.moves);
    moves.sort();
    assert_eq!((moves, ours(&found.loses_data), ours(&found.blocked), ours(&found.stays)), (vec!["free".into(), "guarded".into()], vec!["free".into()], vec!["guarded".into()], vec!["alone".into()]), "{found:?}");
    assert_eq!(found.other_nodes, 1);
    assert!(settled().await, "a plan changes nothing");

    // The budget holds the drain until it is gone.
    let cancel = CancellationToken::new();
    let (drained, ()) = tokio::join!(drain(&panel, &node, &cancel, |line| println!("{line}")), async {
        tokio::time::sleep(Duration::from_secs(8)).await;
        let on_node = pods_on(&admin, &node).await.unwrap();
        assert!(on_node.iter().any(|p| name(p).contains("/guarded-")), "the budget is respected");
        budgets.delete("guarded", &DeleteParams::default()).await.unwrap();
    });
    drained.unwrap();
    let left: Vec<_> = pods_on(&admin, &node).await.unwrap().iter().map(name).filter(|n| n.starts_with(NS)).collect();
    assert_eq!(left, ["panel-drain/alone"]);
    let state = |n: Node| n.spec.unwrap().unschedulable.unwrap_or(false);
    let nodes = Api::<Node>::all(admin.clone());
    assert!(state(nodes.get(&node).await.unwrap()));
    cordon(&panel, &node, false).await.unwrap();
    assert!(!state(nodes.get(&node).await.unwrap()));
    all.delete(NS, &DeleteParams::default()).await.unwrap();
}
