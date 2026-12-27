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
#[path = "../../tests/feature/k8s/revisions.rs"]
mod feature_tests;
