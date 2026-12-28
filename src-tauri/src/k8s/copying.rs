//! Data that is on several servers at once: databases of CloudNativePG, which copy themselves,
//! and volumes of Longhorn, which copies the disk under a program.

use crate::k8s::outage::App;
use crate::k8s::snapshot::Inputs;
use futures::future::try_join;
use k8s_openapi::api::core::v1::{PersistentVolume, Pod};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kube::{Api, Client};
use serde::Serialize;
use std::collections::BTreeSet;
use std::time::Duration;

const POSTGRES: &str = "postgresql.cnpg.io";
const LONGHORN: &str = "longhorn.io";
const LONGHORN_DRIVER: &str = "driver.longhorn.io";
const ANSWER_WITHIN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    Postgres,
    Longhorn,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Copied {
    pub way: Way,
    pub namespace: String,
    /// Of the database, or of the claim.
    pub name: String,
    /// The node of the copy that is written to. A volume has none.
    pub main: Option<String>,
    /// Nodes with a copy that is complete.
    pub on: BTreeSet<String>,
    pub ready: usize,
    pub wanted: usize,
    /// What was written is on a second server before the program hears that it is saved.
    pub waits: bool,
    /// What the operator says when not all is well.
    pub state: Option<String>,
}

impl Copied {
    pub fn title(&self) -> String {
        format!("{}/{}", self.namespace, self.name)
    }

    /// One server may die, and the data is still there.
    pub fn survives(&self) -> bool {
        self.on.len() > 1
    }

    /// The main copy answers on another server, so nothing is lost with this one.
    pub fn goes_on_without(&self, node: &str) -> bool {
        self.way == Way::Postgres && self.main.as_deref().is_some_and(|main| main != node)
    }

    /// Whether this is the database that these pods are.
    pub fn is_of(&self, app: &App) -> bool {
        self.way == Way::Postgres && app.kind == "Cluster" && app.namespace == self.namespace && app.name == self.name
    }
}

pub fn made_by_postgres(owners: Option<&[OwnerReference]>) -> bool {
    owners.unwrap_or_default().iter().any(|o| o.controller == Some(true) && o.kind == "Cluster" && o.api_version.starts_with(POSTGRES))
}

pub fn on_longhorn(volume: &PersistentVolume) -> bool {
    volume.spec.as_ref().and_then(|s| s.csi.as_ref()).is_some_and(|c| c.driver == LONGHORN_DRIVER)
}

fn text(value: &serde_json::Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn number(value: &serde_json::Value) -> usize {
    value.as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or_default()
}

/// Not by its containers: on a server that died they stay ready in the books.
fn answers(pod: &Pod) -> bool {
    let conditions = pod.status.iter().flat_map(|s| s.conditions.iter().flatten());
    pod.metadata.deletion_timestamp.is_none() && conditions.into_iter().any(|c| c.type_ == "Ready" && c.status == "True")
}

pub fn postgres(cluster: &DynamicObject, inputs: &Inputs) -> Copied {
    let namespace = cluster.metadata.namespace.clone().unwrap_or_default();
    let (spec, status) = (&cluster.data["spec"], &cluster.data["status"]);
    let node = |name: &str| {
        let here = |p: &&std::sync::Arc<Pod>| p.metadata.namespace.as_deref() == Some(&namespace) && p.metadata.name.as_deref() == Some(name) && answers(p);
        inputs.pods.iter().find(here).and_then(|p| p.spec.as_ref()?.node_name.clone())
    };
    let healthy: Vec<String> = status["instancesStatus"]["healthy"].as_array().into_iter().flatten().filter_map(text).filter_map(|name| node(&name)).collect();
    let wanted = number(&spec["instances"]);
    Copied {
        way: Way::Postgres,
        name: cluster.metadata.name.clone().unwrap_or_default(),
        main: text(&status["currentPrimary"]).and_then(|name| node(&name)),
        ready: healthy.len(),
        on: healthy.into_iter().collect(),
        wanted,
        waits: spec["postgresql"]["synchronous"].is_object() || number(&spec["minSyncReplicas"]) > 0,
        state: text(&status["phase"]).filter(|phase| phase != "Cluster in healthy state"),
        namespace,
    }
}

/// `None` for a volume that no claim uses.
pub fn longhorn(volume: &DynamicObject, replicas: &[DynamicObject]) -> Option<Copied> {
    let status = &volume.data["status"];
    let name = volume.metadata.name.as_deref()?;
    // A copy that is still being filled was never healthy.
    let complete = replicas.iter().map(|r| &r.data["spec"]).filter(|s| s["volumeName"] == name && text(&s["healthyAt"]).is_some() && text(&s["failedAt"]).is_none());
    let nodes: Vec<String> = complete.filter_map(|s| text(&s["nodeID"])).collect();
    Some(Copied {
        way: Way::Longhorn,
        namespace: text(&status["kubernetesStatus"]["namespace"])?,
        name: text(&status["kubernetesStatus"]["pvcName"])?,
        main: None,
        ready: nodes.len(),
        on: nodes.into_iter().collect(),
        wanted: number(&volume.data["spec"]["numberOfReplicas"]),
        waits: true,
        state: text(&status["robustness"]).filter(|state| state == "degraded" || state == "faulted"),
    })
}

async fn all(client: &Client, group: &str, version: &str, kind: &str) -> Result<Vec<DynamicObject>, String> {
    let resource = ApiResource::from_gvk(&GroupVersionKind::gvk(group, version, kind));
    let api: Api<DynamicObject> = Api::all_with(client.clone(), &resource);
    let list = tokio::time::timeout(ANSWER_WITHIN, async { api.list(&ListParams::default()).await });
    match list.await {
        Err(_) => Err(format!("no answer in {} s", ANSWER_WITHIN.as_secs())),
        Ok(Err(kube::Error::Api(status))) if status.code == 403 => Err("this app may not read it. deploy/panel-rbac.yaml has the right for it".to_string()),
        Ok(list) => list.map(|l| l.items).map_err(|e| e.to_string()),
    }
}

/// One database by its name, whether it is finished or not.
pub async fn database(client: &Client, namespace: &str, name: &str, pods: &[Pod]) -> Result<Option<Copied>, String> {
    let resource = ApiResource::from_gvk(&GroupVersionKind::gvk(POSTGRES, "v1", "Cluster"));
    let api: Api<DynamicObject> = Api::namespaced_with(client.clone(), namespace, &resource);
    let found = api.get_opt(name).await.map_err(|e| e.to_string())?;
    let inputs = Inputs { pods: pods.iter().cloned().map(std::sync::Arc::new).collect(), ..Default::default() };
    Ok(found.map(|cluster| postgres(&cluster, &inputs)))
}

/// All databases that copy themselves. Asks only when there are pods of one.
pub async fn databases(client: &Client, inputs: &Inputs) -> Result<Vec<Copied>, String> {
    if !inputs.pods.iter().any(|p| made_by_postgres(p.metadata.owner_references.as_deref())) {
        return Ok(Vec::new());
    }
    Ok(all(client, POSTGRES, "v1", "Cluster").await?.iter().map(|c| postgres(c, inputs)).collect())
}

/// Asks only for what the pods and volumes show to be there: a cluster without these programs does
/// not know their objects, and an account may not be allowed to read them.
pub async fn copied(client: &Client, inputs: &Inputs, volumes: &[PersistentVolume]) -> (Vec<Copied>, Vec<String>) {
    let (mut found, mut not_known) = (Vec::new(), Vec::new());
    match databases(client, inputs).await {
        Ok(databases) => found.extend(databases),
        Err(why) => not_known.push(format!("Copies of databases: {why}")),
    }
    if volumes.iter().any(on_longhorn) {
        match try_join(all(client, LONGHORN, "v1beta2", "Volume"), all(client, LONGHORN, "v1beta2", "Replica")).await {
            Ok((volumes, replicas)) => found.extend(volumes.iter().filter_map(|v| longhorn(v, &replicas))),
            Err(why) => not_known.push(format!("Copies of Longhorn: {why}")),
        }
    }
    (found, not_known)
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/copying.rs"]
mod tests;
