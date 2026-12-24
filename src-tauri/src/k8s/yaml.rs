//! A workload's definition as YAML: to read, and to change after the server has checked it.

use crate::runtime::model::split_id;
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::batch::v1::{CronJob, Job};
use kube::api::{ApiResource, DynamicObject, PostParams};
use kube::{Api, Client};

fn resource(kind: &str) -> Result<ApiResource, String> {
    Ok(match kind {
        "Deployment" => ApiResource::erase::<Deployment>(&()),
        "StatefulSet" => ApiResource::erase::<StatefulSet>(&()),
        "DaemonSet" => ApiResource::erase::<DaemonSet>(&()),
        "Job" => ApiResource::erase::<Job>(&()),
        "CronJob" => ApiResource::erase::<CronJob>(&()),
        other => return Err(format!("No YAML for a {other}")),
    })
}

/// Without what only the cluster writes and nobody edits.
fn to_yaml(mut object: DynamicObject) -> Result<String, String> {
    object.metadata.managed_fields = None;
    if let Some(data) = object.data.as_object_mut() {
        data.remove("status");
    }
    serde_norway::to_string(&object).map_err(|e| e.to_string())
}

/// The edited text, refused when it is no longer the workload that was opened.
fn parse_edit(yaml: &str, kind: &str, namespace: &str, name: &str) -> Result<DynamicObject, String> {
    let object: DynamicObject = serde_norway::from_str(yaml).map_err(|e| format!("Bad YAML: {e}"))?;
    let same = object.types.as_ref().is_some_and(|t| t.kind == kind)
        && object.metadata.name.as_deref() == Some(name)
        && object.metadata.namespace.as_deref() == Some(namespace);
    if !same {
        return Err(format!("The kind, namespace and name must stay {kind} {namespace}/{name}"));
    }
    if object.metadata.resource_version.is_none() {
        return Err(
            "Keep metadata.resourceVersion: it stops this edit from overwriting a newer change".to_string(),
        );
    }
    Ok(object)
}

pub async fn read(client: &Client, workload_id: &str) -> Result<String, String> {
    let (kind, namespace, name) = split_id(workload_id)?;
    let api: Api<DynamicObject> = Api::namespaced_with(client.clone(), namespace, &resource(kind)?);
    to_yaml(api.get(name).await.map_err(|e| e.to_string())?)
}

/// Replaces the definition and returns it as the server has it. With `dry_run` the server only
/// checks it and fills in its defaults: what the diff is made from.
pub async fn replace(client: &Client, workload_id: &str, yaml: &str, dry_run: bool) -> Result<String, String> {
    let (kind, namespace, name) = split_id(workload_id)?;
    let object = parse_edit(yaml, kind, namespace, name)?;
    let api: Api<DynamicObject> = Api::namespaced_with(client.clone(), namespace, &resource(kind)?);
    let params = PostParams { dry_run, ..Default::default() };
    to_yaml(api.replace(name, &params, &object).await.map_err(|e| e.to_string())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: web\n  namespace: shop\n  resourceVersion: '7'\nspec:\n  replicas: 1\n";

    #[test]
    fn an_edit_must_stay_the_same_workload() {
        assert!(parse_edit(YAML, "Deployment", "shop", "web").is_ok());
        assert!(parse_edit(YAML, "Deployment", "shop", "api").is_err());
        assert!(parse_edit(YAML, "Deployment", "other", "web").is_err());
        assert!(parse_edit(YAML, "StatefulSet", "shop", "web").is_err());
        let unversioned = YAML.replace("  resourceVersion: '7'\n", "");
        assert!(parse_edit(&unversioned, "Deployment", "shop", "web").unwrap_err().contains("resourceVersion"));
    }
}
