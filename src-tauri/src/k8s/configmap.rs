//! One ConfigMap: to read, and to change key by key. Only the changed keys are sent, so
//! `binaryData` and everything else stays as it is.

use crate::audit;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::config::KeyInfo;
use crate::k8s::rights::{explain, READ_ROLE};
use k8s_openapi::api::core::v1::ConfigMap;
use kube::api::{Patch, PatchParams};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use tauri::State;

const GRANT: &str = "To allow it, bind the optional role infra-panel-configmap-editor, and read its comment in deploy/panel-rbac.yaml first.";
const CONFLICT: &str = "Somebody changed this ConfigMap after you opened it, so nothing was saved. Load it again and repeat your change.";

/// The new value of each changed key; `None` removes it.
pub type Changes = BTreeMap<String, Option<String>>;

#[derive(Debug, Serialize)]
pub struct ConfigMapContent {
    pub namespace: String,
    pub name: String,
    pub data: BTreeMap<String, String>,
    /// Shown by name only, and never changed.
    pub binary: Vec<KeyInfo>,
    pub immutable: bool,
    /// Goes back with a change: a newer one in the cluster refuses it.
    pub version: String,
}

impl From<ConfigMap> for ConfigMapContent {
    fn from(map: ConfigMap) -> Self {
        let binary = map.binary_data.unwrap_or_default().into_iter();
        ConfigMapContent {
            namespace: map.metadata.namespace.unwrap_or_default(),
            name: map.metadata.name.unwrap_or_default(),
            data: map.data.unwrap_or_default(),
            binary: binary.map(|(name, value)| KeyInfo { name, bytes: value.0.len() }).collect(),
            immutable: map.immutable.unwrap_or(false),
            version: map.metadata.resource_version.unwrap_or_default(),
        }
    }
}

pub async fn read(client: &Client, namespace: &str, name: &str) -> Result<ConfigMapContent, String> {
    let api = Api::<ConfigMap>::namespaced(client.clone(), namespace);
    api.get(name).await.map(Into::into).map_err(|e| explain("read this ConfigMap", READ_ROLE, e))
}

/// Without this the check on the version would be skipped by the cluster.
fn check(version: &str, changes: &Changes) -> Result<(), String> {
    if version.is_empty() {
        return Err("The version of the ConfigMap is missing: load it again".to_string());
    }
    if changes.is_empty() {
        return Err("Nothing was changed".to_string());
    }
    Ok(())
}

async fn apply(conn: &ClusterConn, namespace: &str, name: &str, version: &str, changes: &Changes, dry_run: bool) -> Result<ConfigMapContent, String> {
    check(version, changes)?;
    if read(&conn.client, namespace, name).await?.immutable {
        return Err(format!("{name} is immutable: it cannot be changed, only replaced by a new one"));
    }
    let patch = json!({ "metadata": { "resourceVersion": version }, "data": changes });
    let params = PatchParams { dry_run, ..Default::default() };
    // A repeated request would meet its own change and report a conflict.
    let api = Api::<ConfigMap>::namespaced(conn.client_once.clone(), namespace);
    match api.patch(name, &params, &Patch::Merge(&patch)).await {
        Ok(map) => Ok(map.into()),
        Err(kube::Error::Api(status)) if status.code == 409 => Err(CONFLICT.to_string()),
        Err(e) => Err(explain("change ConfigMaps", GRANT, e)),
    }
}

/// Names only: a value may be something that must not stay in the log.
fn changed_keys(changes: &Changes) -> String {
    let names = changes.iter().map(|(key, value)| match value {
        Some(_) => key.clone(),
        None => format!("{key} (removed)"),
    });
    format!("keys: {}", names.collect::<Vec<_>>().join(", "))
}

/// With `dry_run` the cluster only checks the change: the answer is what it would become.
pub async fn change(pool: &DbPool, conn: &ClusterConn, namespace: &str, name: &str, version: &str, changes: &Changes, dry_run: bool) -> Result<ConfigMapContent, String> {
    ensure_writable(&conn.cluster)?;
    let result = apply(conn, namespace, name, version, changes, dry_run).await;
    if !dry_run {
        let target = format!("{namespace}/{name}");
        audit::record(pool, "cluster", &conn.cluster.id, "edit-configmap", &target, Some(changed_keys(changes)), &result).await;
    }
    result
}

#[tauri::command]
pub async fn get_configmap(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, namespace: String, name: String) -> CmdResult<ConfigMapContent> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    read(&conn.client, &namespace, &name).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn change_configmap(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    namespace: String,
    name: String,
    version: String,
    changes: Changes,
    dry_run: bool,
) -> CmdResult<ConfigMapContent> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    change(pool.inner(), &conn, &namespace, &name, &version, &changes, dry_run).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_needs_the_version_it_was_made_from() {
        let changes = Changes::from([("a".to_string(), Some("1".to_string()))]);
        assert!(check("7", &changes).is_ok());
        assert!(check("", &changes).is_err());
        assert!(check("7", &Changes::new()).is_err());
    }

    #[test]
    fn the_log_gets_names_and_no_values() {
        let changes = Changes::from([("a.conf".to_string(), Some("hunter2".to_string())), ("b".to_string(), None)]);
        assert_eq!(changed_keys(&changes), "keys: a.conf, b (removed)");
    }
}
