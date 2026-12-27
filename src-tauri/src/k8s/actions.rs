//! What the panel can change by hand. Nothing here deletes a namespace, a volume or a workload:
//! the widest action is deleting one pod, which its controller replaces.

use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use kube::api::{DeleteParams, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde_json::json;
use std::time::Duration;

/// Labels the Job controller adds by itself; a copy must not carry them.
const JOB_OWNED_LABELS: [&str; 4] = [
    "controller-uid",
    "job-name",
    "batch.kubernetes.io/controller-uid",
    "batch.kubernetes.io/job-name",
];

fn err(action: &str, target: &str, error: kube::Error) -> String {
    format!("{action} {target}: {error}")
}

/// A rolling restart: the same thing `kubectl rollout restart` does.
pub async fn restart(client: &Client, kind: &str, namespace: &str, name: &str) -> Result<(), String> {
    let patch = Patch::Merge(json!({
        "spec": { "template": { "metadata": { "annotations": {
            "kubectl.kubernetes.io/restartedAt": chrono::Utc::now().to_rfc3339(),
        }}}}
    }));
    let params = PatchParams::default();
    let result = match kind {
        "Deployment" => Api::<Deployment>::namespaced(client.clone(), namespace)
            .patch(name, &params, &patch)
            .await
            .map(|_| ()),
        "StatefulSet" => Api::<StatefulSet>::namespaced(client.clone(), namespace)
            .patch(name, &params, &patch)
            .await
            .map(|_| ()),
        "DaemonSet" => Api::<DaemonSet>::namespaced(client.clone(), namespace)
            .patch(name, &params, &patch)
            .await
            .map(|_| ()),
        other => return Err(format!("A {other} cannot be restarted")),
    };
    result.map_err(|e| err("Restart", name, e))
}

pub async fn scale(client: &Client, kind: &str, namespace: &str, name: &str, replicas: i32) -> Result<(), String> {
    if replicas < 0 {
        return Err("Replicas cannot be negative".to_string());
    }
    let patch = Patch::Merge(json!({ "spec": { "replicas": replicas } }));
    let params = PatchParams::default();
    let result = match kind {
        "Deployment" => Api::<Deployment>::namespaced(client.clone(), namespace)
            .patch_scale(name, &params, &patch)
            .await
            .map(|_| ()),
        "StatefulSet" => Api::<StatefulSet>::namespaced(client.clone(), namespace)
            .patch_scale(name, &params, &patch)
            .await
            .map(|_| ()),
        other => return Err(format!("A {other} cannot be scaled")),
    };
    result.map_err(|e| err("Scale", name, e))
}

pub async fn delete_pod(client: &Client, namespace: &str, name: &str) -> Result<(), String> {
    Api::<Pod>::namespaced(client.clone(), namespace)
        .delete(name, &DeleteParams::default())
        .await
        .map(|_| ())
        .map_err(|e| err("Delete pod", name, e))
}

/// A Job's pod template cannot change and a finished Job does not run again, so "run it again"
/// is: delete the Job and create it anew from its own definition.
pub fn job_copy(old: &Job) -> Job {
    let strip = |labels: &Option<std::collections::BTreeMap<String, String>>| {
        labels.as_ref().map(|labels| {
            labels
                .iter()
                .filter(|(key, _)| !JOB_OWNED_LABELS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
    };

    let mut job = Job {
        metadata: ObjectMeta {
            name: old.metadata.name.clone(),
            namespace: old.metadata.namespace.clone(),
            labels: strip(&old.metadata.labels),
            annotations: old.metadata.annotations.clone(),
            owner_references: old.metadata.owner_references.clone(),
            ..Default::default()
        },
        spec: old.spec.clone(),
        status: None,
    };
    if let Some(spec) = job.spec.as_mut() {
        if spec.manual_selector != Some(true) {
            spec.selector = None;
            if let Some(meta) = spec.template.metadata.as_mut() {
                meta.labels = strip(&meta.labels);
            }
        }
    }
    job
}

pub async fn rerun_job(client: &Client, namespace: &str, name: &str) -> Result<(), String> {
    let api = Api::<Job>::namespaced(client.clone(), namespace);
    let old = api.get(name).await.map_err(|e| err("Read job", name, e))?;
    let job = job_copy(&old);

    api.delete(name, &DeleteParams::foreground())
        .await
        .map_err(|e| err("Delete job", name, e))?;
    // The old Job and its pods must be gone before the same name can be created again.
    let gone = async {
        while api.get_opt(name).await.map_err(|e| err("Read job", name, e))?.is_some() {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok::<(), String>(())
    };
    tokio::time::timeout(Duration::from_secs(90), gone)
        .await
        .map_err(|_| format!("Job {name} was not removed in 90 s; it was not started again"))??;

    api.create(&PostParams::default(), &job)
        .await
        .map(|_| ())
        .map_err(|e| err("Create job", name, e))
}

/// A paused CronJob starts nothing. What runs already goes on.
pub async fn suspend_cronjob(client: &Client, namespace: &str, name: &str, suspend: bool) -> Result<(), String> {
    Api::<CronJob>::namespaced(client.clone(), namespace)
        .patch(name, &PatchParams::default(), &Patch::Merge(json!({ "spec": { "suspend": suspend } })))
        .await
        .map(|_| ())
        .map_err(|e| err(if suspend { "Pause" } else { "Resume" }, name, e))
}

/// Runs a CronJob once, now: the same as `kubectl create job --from=cronjob/<name>`.
pub async fn trigger_cronjob(client: &Client, namespace: &str, name: &str) -> Result<String, String> {
    let cronjob = Api::<CronJob>::namespaced(client.clone(), namespace)
        .get(name)
        .await
        .map_err(|e| err("Read cronjob", name, e))?;
    let template = cronjob.spec.job_template.clone();

    let suffix = chrono::Utc::now().format("%m%d%H%M%S");
    let stem: String = name.chars().take(40).collect();
    let job_name = format!("{stem}-manual-{suffix}");
    let mut annotations = template
        .metadata
        .as_ref()
        .and_then(|m| m.annotations.clone())
        .unwrap_or_default();
    annotations.insert("cronjob.kubernetes.io/instantiate".to_string(), "manual".to_string());

    let job = Job {
        metadata: ObjectMeta {
            name: Some(job_name.clone()),
            namespace: Some(namespace.to_string()),
            labels: template.metadata.as_ref().and_then(|m| m.labels.clone()),
            annotations: Some(annotations),
            owner_references: cronjob.metadata.uid.clone().map(|uid| {
                vec![OwnerReference {
                    api_version: "batch/v1".to_string(),
                    kind: "CronJob".to_string(),
                    name: name.to_string(),
                    uid,
                    controller: Some(true),
                    block_owner_deletion: Some(true),
                }]
            }),
            ..Default::default()
        },
        spec: template.spec,
        status: None,
    };
    Api::<Job>::namespaced(client.clone(), namespace)
        .create(&PostParams::default(), &job)
        .await
        .map_err(|e| err("Create job", &job_name, e))?;
    Ok(job_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use k8s_openapi::api::batch::v1::JobSpec;
    use k8s_openapi::api::core::v1::PodTemplateSpec;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;

    #[test]
    fn a_job_copy_drops_what_the_controller_added() {
        let labels = |extra: &str| {
            Some(
                [
                    ("app".to_string(), "migrate".to_string()),
                    (extra.to_string(), "abc".to_string()),
                ]
                .into_iter()
                .collect(),
            )
        };
        let old = Job {
            metadata: ObjectMeta {
                name: Some("migrate".into()),
                namespace: Some("platform".into()),
                uid: Some("old-uid".into()),
                resource_version: Some("42".into()),
                labels: labels("batch.kubernetes.io/controller-uid"),
                ..Default::default()
            },
            spec: Some(JobSpec {
                selector: Some(LabelSelector::default()),
                template: PodTemplateSpec {
                    metadata: Some(ObjectMeta {
                        labels: labels("job-name"),
                        ..Default::default()
                    }),
                    spec: None,
                },
                ..Default::default()
            }),
            status: Some(Default::default()),
        };

        let copy = job_copy(&old);
        assert_eq!(copy.metadata.name.as_deref(), Some("migrate"));
        assert_eq!(copy.metadata.uid, None);
        assert_eq!(copy.metadata.resource_version, None);
        assert!(copy.status.is_none());
        let spec = copy.spec.unwrap();
        assert!(spec.selector.is_none());
        let pod_labels = spec.template.metadata.unwrap().labels.unwrap();
        assert_eq!(pod_labels.len(), 1);
        assert_eq!(pod_labels["app"], "migrate");
        assert_eq!(copy.metadata.labels.unwrap().len(), 1);
    }
}
