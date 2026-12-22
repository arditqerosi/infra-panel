//! A workload owned by an autoscaler cannot simply be scaled by hand: the autoscaler puts the
//! number back within seconds. Pausing it first is how a manual number holds.

use crate::k8s::snapshot::{HPA_PAUSED_MAX, HPA_PAUSED_MIN, KEDA_PAUSED, KEDA_PAUSED_REPLICAS};
use crate::k8s::watch::{has_keda, scaled_object_resource};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kube::api::{DynamicObject, ListParams, Patch, PatchParams};
use kube::{Api, Client};
use serde_json::json;

#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    Keda { name: String, paused: bool },
    Hpa { name: String, paused: bool },
}

impl Owner {
    pub fn describe(&self) -> String {
        match self {
            Owner::Keda { name, .. } => format!("KEDA ScaledObject '{name}'"),
            Owner::Hpa { name, .. } => format!("HorizontalPodAutoscaler '{name}'"),
        }
    }

    pub fn paused(&self) -> bool {
        match self {
            Owner::Keda { paused, .. } | Owner::Hpa { paused, .. } => *paused,
        }
    }
}

fn annotation<'a>(annotations: &'a Option<std::collections::BTreeMap<String, String>>, key: &str) -> Option<&'a str> {
    annotations.as_ref()?.get(key).map(String::as_str)
}

pub async fn find(client: &Client, namespace: &str, kind: &str, name: &str) -> Result<Option<Owner>, String> {
    if has_keda(client).await {
        let api: Api<DynamicObject> =
            Api::namespaced_with(client.clone(), namespace, &scaled_object_resource());
        let objects = api.list(&ListParams::default()).await.map_err(|e| e.to_string())?;
        for object in objects.items {
            let target = &object.data["spec"]["scaleTargetRef"];
            if target["name"].as_str() == Some(name)
                && target["kind"].as_str().unwrap_or("Deployment") == kind
            {
                let annotations = &object.metadata.annotations;
                return Ok(Some(Owner::Keda {
                    name: object.metadata.name.unwrap_or_default(),
                    paused: annotation(annotations, KEDA_PAUSED_REPLICAS).is_some()
                        || annotation(annotations, KEDA_PAUSED) == Some("true"),
                }));
            }
        }
    }

    let hpas = Api::<HorizontalPodAutoscaler>::namespaced(client.clone(), namespace)
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    for hpa in hpas.items {
        let owned_by_keda = hpa
            .metadata
            .owner_references
            .as_ref()
            .is_some_and(|owners| owners.iter().any(|o| o.kind == "ScaledObject"));
        let spec = &hpa.spec;
        if !owned_by_keda && spec.scale_target_ref.kind == kind && spec.scale_target_ref.name == name {
            return Ok(Some(Owner::Hpa {
                paused: annotation(&hpa.metadata.annotations, HPA_PAUSED_MIN).is_some(),
                name: hpa.metadata.name.unwrap_or_default(),
            }));
        }
    }
    Ok(None)
}

/// Holds the workload at `replicas` until `resume`.
pub async fn pause(client: &Client, namespace: &str, owner: &Owner, replicas: i32) -> Result<(), String> {
    let params = PatchParams::default();
    match owner {
        Owner::Keda { name, .. } => {
            // KEDA's own switch: it scales the target to this number and stops autoscaling.
            let api: Api<DynamicObject> =
                Api::namespaced_with(client.clone(), namespace, &scaled_object_resource());
            let patch = json!({ "metadata": { "annotations": { KEDA_PAUSED_REPLICAS: replicas.to_string() } } });
            api.patch(name, &params, &Patch::Merge(&patch))
                .await
                .map(|_| ())
                .map_err(|e| format!("Pause {name}: {e}"))
        }
        Owner::Hpa { name, .. } => {
            if replicas < 1 {
                return Err(
                    "A HorizontalPodAutoscaler cannot hold 0 replicas. Scale to 1 or more.".to_string(),
                );
            }
            // An HPA has no pause. Pinning min = max = N holds the number; the real limits are
            // kept on the object so `resume` can put them back.
            let api = Api::<HorizontalPodAutoscaler>::namespaced(client.clone(), namespace);
            let hpa = api.get(name).await.map_err(|e| format!("Read {name}: {e}"))?;
            let spec = hpa.spec;
            let annotations = &hpa.metadata.annotations;
            let original_min = annotation(annotations, HPA_PAUSED_MIN)
                .map(str::to_string)
                .unwrap_or_else(|| spec.min_replicas.unwrap_or(1).to_string());
            let original_max = annotation(annotations, HPA_PAUSED_MAX)
                .map(str::to_string)
                .unwrap_or_else(|| spec.max_replicas.to_string());
            let patch = json!({
                "metadata": { "annotations": { HPA_PAUSED_MIN: original_min, HPA_PAUSED_MAX: original_max } },
                "spec": { "minReplicas": replicas, "maxReplicas": replicas },
            });
            api.patch(name, &params, &Patch::Merge(&patch))
                .await
                .map(|_| ())
                .map_err(|e| format!("Pause {name}: {e}"))
        }
    }
}

pub async fn resume(client: &Client, namespace: &str, owner: &Owner) -> Result<(), String> {
    let params = PatchParams::default();
    match owner {
        Owner::Keda { name, .. } => {
            let api: Api<DynamicObject> =
                Api::namespaced_with(client.clone(), namespace, &scaled_object_resource());
            let patch = json!({ "metadata": { "annotations": { KEDA_PAUSED_REPLICAS: null, KEDA_PAUSED: null } } });
            api.patch(name, &params, &Patch::Merge(&patch))
                .await
                .map(|_| ())
                .map_err(|e| format!("Resume {name}: {e}"))
        }
        Owner::Hpa { name, .. } => {
            let api = Api::<HorizontalPodAutoscaler>::namespaced(client.clone(), namespace);
            let hpa = api.get(name).await.map_err(|e| format!("Read {name}: {e}"))?;
            let annotations = &hpa.metadata.annotations;
            let (Some(min), Some(max)) = (
                annotation(annotations, HPA_PAUSED_MIN).and_then(|v| v.parse::<i32>().ok()),
                annotation(annotations, HPA_PAUSED_MAX).and_then(|v| v.parse::<i32>().ok()),
            ) else {
                return Err(format!("{name} was not paused by this panel"));
            };
            let patch = json!({
                "metadata": { "annotations": { HPA_PAUSED_MIN: null, HPA_PAUSED_MAX: null } },
                "spec": { "minReplicas": min, "maxReplicas": max },
            });
            api.patch(name, &params, &Patch::Merge(&patch))
                .await
                .map(|_| ())
                .map_err(|e| format!("Resume {name}: {e}"))
        }
    }
}
