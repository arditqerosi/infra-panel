//! Maintenance of a node: closed for new pods (cordon), and emptied (drain) through the eviction
//! API, which respects the disruption budgets. Nothing here is ever forced. `plan` and `drain` take
//! the client that does not try again by itself.

use k8s_openapi::api::core::v1::{Node, Pod};
use kube::api::{EvictParams, ListParams, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::json;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const TRY_AGAIN: Duration = Duration::from_secs(5);
/// For one pod: a budget that never lets it go must not hold up everything.
const PATIENCE: Duration = Duration::from_secs(300);
const RIGHTS: &str = "This app may not do that here. deploy/panel-rbac.yaml has the optional role infra-panel-nodes for it.";

fn told(error: kube::Error) -> String {
    match &error {
        kube::Error::Api(status) if status.code == 403 => RIGHTS.to_string(),
        kube::Error::Api(status) => status.message.clone(),
        _ => error.to_string(),
    }
}

pub async fn cordon(client: &Client, node: &str, closed: bool) -> Result<(), String> {
    Api::<Node>::all(client.clone())
        .patch(node, &PatchParams::default(), &Patch::Merge(json!({ "spec": { "unschedulable": closed } })))
        .await
        .map(|_| ())
        .map_err(told)
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct DrainPlan {
    /// Started again on another node.
    pub moves: Vec<String>,
    /// Of those: what they keep in a temporary folder (`emptyDir`) is gone.
    pub loses_data: Vec<String>,
    /// A budget does not let them go now.
    pub blocked: Vec<String>,
    /// Nothing would start them again, so they are left alone.
    pub stays: Vec<String>,
    /// Other nodes that take pods. With none, everything that moves stops.
    pub other_nodes: usize,
}

fn name(pod: &Pod) -> String {
    format!("{}/{}", pod.metadata.namespace.as_deref().unwrap_or_default(), pod.metadata.name.as_deref().unwrap_or_default())
}

enum Sort {
    /// Belongs to the node itself, or has ended.
    Ignored,
    Stays,
    Moves,
}

fn sort(pod: &Pod) -> Sort {
    let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
    let mirror = pod.metadata.annotations.as_ref().is_some_and(|a| a.contains_key("kubernetes.io/config.mirror"));
    if mirror || matches!(phase, Some("Succeeded" | "Failed")) || pod.metadata.deletion_timestamp.is_some() {
        return Sort::Ignored;
    }
    match pod.metadata.owner_references.iter().flatten().find(|owner| owner.controller == Some(true)) {
        Some(owner) if owner.kind == "DaemonSet" => Sort::Ignored,
        Some(_) => Sort::Moves,
        None => Sort::Stays,
    }
}

async fn pods_on(client: &Client, node: &str) -> Result<Vec<Pod>, String> {
    let list = ListParams::default().fields(&format!("spec.nodeName={node}"));
    Ok(Api::<Pod>::all(client.clone()).list(&list).await.map_err(told)?.items)
}

async fn evict(client: &Client, pod: &Pod, dry_run: bool) -> kube::Result<()> {
    let params = EvictParams { post_options: PostParams { dry_run, ..Default::default() }, ..Default::default() };
    Api::<Pod>::namespaced(client.clone(), pod.metadata.namespace.as_deref().unwrap_or_default())
        .evict(pod.metadata.name.as_deref().unwrap_or_default(), &params)
        .await
        .map(|_| ())
}

/// What a drain would do. It asks the cluster for each pod and changes nothing.
pub async fn plan(client: &Client, node: &str) -> Result<DrainPlan, String> {
    let nodes = Api::<Node>::all(client.clone()).list(&ListParams::default()).await.map_err(told)?.items;
    let closed = |n: &Node| {
        let spec = n.spec.as_ref();
        spec.is_some_and(|s| s.unschedulable == Some(true) || s.taints.iter().flatten().any(|t| t.effect != "PreferNoSchedule"))
    };
    let mut plan = DrainPlan {
        other_nodes: nodes.iter().filter(|n| n.metadata.name.as_deref() != Some(node) && !closed(n)).count(),
        ..Default::default()
    };
    for pod in pods_on(client, node).await? {
        match sort(&pod) {
            Sort::Ignored => {}
            Sort::Stays => plan.stays.push(name(&pod)),
            Sort::Moves => {
                match evict(client, &pod, true).await {
                    Ok(()) => {}
                    Err(kube::Error::Api(status)) if status.code == 429 => plan.blocked.push(name(&pod)),
                    Err(e) => return Err(told(e)),
                }
                if pod.spec.iter().flat_map(|s| s.volumes.iter().flatten()).any(|v| v.empty_dir.is_some()) {
                    plan.loses_data.push(name(&pod));
                }
                plan.moves.push(name(&pod));
            }
        }
    }
    Ok(plan)
}

/// Closes the node and moves its pods, one after another. Stopping leaves the node closed.
pub async fn drain(client: &Client, node: &str, cancel: &CancellationToken, mut say: impl FnMut(String)) -> Result<(), String> {
    cordon(client, node, true).await?;
    let pods: Vec<Pod> = pods_on(client, node).await?.into_iter().filter(|pod| matches!(sort(pod), Sort::Moves)).collect();
    let mut left = Vec::new();
    for pod in &pods {
        say(format!("Moving {}", name(pod)));
        let gone = async {
            loop {
                match evict(client, pod, false).await {
                    Ok(()) => break,
                    Err(kube::Error::Api(status)) if status.code == 404 => return Ok(()),
                    Err(kube::Error::Api(status)) if status.code == 429 => tokio::time::sleep(TRY_AGAIN).await,
                    Err(e) => return Err(told(e)),
                }
            }
            let api = Api::<Pod>::namespaced(client.clone(), pod.metadata.namespace.as_deref().unwrap_or_default());
            // A StatefulSet makes the next one with the same name.
            while let Some(now) = api.get_opt(pod.metadata.name.as_deref().unwrap_or_default()).await.map_err(told)? {
                if now.metadata.uid != pod.metadata.uid {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Ok(())
        };
        tokio::select! {
            _ = cancel.cancelled() => return Err("Stopped. The node stays closed for new pods until it is opened again.".to_string()),
            result = tokio::time::timeout(PATIENCE, gone) => match result {
                Ok(Ok(())) => {}
                Ok(Err(e)) => left.push(format!("{}: {e}", name(pod))),
                Err(_) => left.push(format!("{}: a disruption budget or the pod itself did not let go in 5 minutes", name(pod))),
            }
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("The node is closed, but not empty:\n{}", left.join("\n")))
    }
}

#[cfg(test)]
mod tests {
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
}
