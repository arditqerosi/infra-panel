//! The earlier versions of a Deployment, and the way back to one: what `kubectl rollout undo` does.
//! Kubernetes keeps them as ReplicaSets, ten by default.

use super::snapshot::replicaset_revision;
use k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
use kube::api::{ListParams, Patch, PatchParams};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Revision {
    pub number: i64,
    pub current: bool,
    pub images: Vec<String>,
    /// When it was first rolled out.
    pub created_at: Option<String>,
}

async fn read(client: &Client, namespace: &str, name: &str) -> Result<(Deployment, Vec<(i64, ReplicaSet)>), String> {
    let deployment = Api::<Deployment>::namespaced(client.clone(), namespace).get(name).await.map_err(|e| e.to_string())?;
    let sets = Api::<ReplicaSet>::namespaced(client.clone(), namespace).list(&ListParams::default()).await.map_err(|e| e.to_string())?;
    let uid = deployment.metadata.uid.clone();
    let mut own: Vec<_> = sets
        .items
        .into_iter()
        .filter(|set| set.metadata.owner_references.iter().flatten().any(|owner| Some(&owner.uid) == uid.as_ref()))
        .filter_map(|set| Some((replicaset_revision(&set)?, set)))
        .collect();
    own.sort_by_key(|(number, _)| -number);
    Ok((deployment, own))
}

/// Newest first; the first one is what runs now.
pub async fn list(client: &Client, namespace: &str, name: &str) -> Result<Vec<Revision>, String> {
    let (_, sets) = read(client, namespace, name).await?;
    Ok(sets
        .into_iter()
        .enumerate()
        .map(|(index, (number, set))| Revision {
            number,
            current: index == 0,
            images: set
                .spec
                .template
                .and_then(|template| template.spec)
                .map(|spec| spec.containers.into_iter().filter_map(|c| c.image).collect())
                .unwrap_or_default(),
            created_at: set.metadata.creation_timestamp.map(|at| at.0.to_string()),
        })
        .collect())
}

pub async fn go_back(client: &Client, namespace: &str, name: &str, number: i64) -> Result<(), String> {
    let (deployment, sets) = read(client, namespace, name).await?;
    if sets.first().is_some_and(|(newest, _)| *newest == number) {
        return Err("This version is the one that runs now".to_string());
    }
    if deployment.spec.paused == Some(true) {
        return Err(format!("The rollout of {name} is paused. Resume it first."));
    }
    let mut template = sets
        .into_iter()
        .find(|(revision, _)| *revision == number)
        .and_then(|(_, set)| set.spec.template)
        .ok_or_else(|| format!("Kubernetes no longer has version {number} of {name}"))?;
    // Added by the controller, which adds it again.
    if let Some(labels) = template.metadata.as_mut().and_then(|meta| meta.labels.as_mut()) {
        labels.remove("pod-template-hash");
    }
    // The whole template and not a merge, which would keep what was added since. `test` refuses
    // it when someone else changed the Deployment in between.
    let patch = serde_json::from_value(json!([
        { "op": "test", "path": "/metadata/resourceVersion", "value": deployment.metadata.resource_version },
        { "op": "replace", "path": "/spec/template", "value": template },
    ]))
    .map_err(|e| e.to_string())?;
    Api::<Deployment>::namespaced(client.clone(), namespace)
        .patch(name, &PatchParams::default(), &Patch::Json::<()>(patch))
        .await
        .map(|_| ())
        .map_err(|e| format!("Go back with {name}: {e}"))
}

#[cfg(test)]
mod tests {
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
}
