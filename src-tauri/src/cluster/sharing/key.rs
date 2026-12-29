//! The deploy key of a project: a kubeconfig that works in its namespaces only. The key itself is
//! written to a file that the person chose, and kept nowhere else.

use super::limits::POD_SECURITY;
use super::{GRANT, MANAGER};
use crate::cluster::model::Cluster;
use crate::cluster::service::ApiAddress;
use crate::k8s::rights::within;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use k8s_openapi::api::authentication::v1::{TokenRequest, TokenRequestSpec};
use k8s_openapi::api::core::v1::{Namespace, ServiceAccount};
use k8s_openapi::api::rbac::v1::{ClusterRole, RoleBinding};
use kube::api::{DeleteParams, ListParams, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::json;
use std::path::Path;

/// The account, and its binding in each namespace.
const ACCOUNT: &str = "infra-panel-deploy";
/// What it may do there. The same rules are in deploy/panel-rbac.yaml.
const ROLE: &str = "infra-panel-project-deploy";
/// Whose they are. A project can change its namespaces, so its objects are found by this.
const PROJECT: &str = "infra-panel/project";
const UNTIL: &str = "infra-panel/key-until";
const DAY: i64 = 24 * 60 * 60;

#[derive(Debug, Serialize)]
pub struct KeyState {
    /// When the newest key ends. `None` = no key was made, or all were ended.
    pub until: Option<String>,
    /// Namespaces where a pod may take over its server: the key would then reach everything.
    pub open: Vec<String>,
}

pub struct NewKey {
    pub token: String,
    /// The cluster may give less time than was asked for.
    pub until: String,
}

fn role() -> serde_json::Value {
    let all = ["get", "list", "watch", "create", "update", "patch", "delete"];
    let look = ["get", "list", "watch"];
    json!({
        "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
        "metadata": { "name": ROLE },
        "rules": [
            { "apiGroups": [""], "resources": ["configmaps", "secrets", "services", "persistentvolumeclaims", "pods"], "verbs": all },
            { "apiGroups": [""], "resources": ["pods/exec", "pods/portforward"], "verbs": ["get", "create"] },
            { "apiGroups": [""], "resources": ["pods/log", "events", "namespaces", "resourcequotas", "limitranges"], "verbs": look },
            { "apiGroups": ["apps"], "resources": ["deployments", "statefulsets", "daemonsets", "deployments/scale", "statefulsets/scale"], "verbs": all },
            { "apiGroups": ["apps"], "resources": ["replicasets"], "verbs": look },
            { "apiGroups": ["batch"], "resources": ["jobs", "cronjobs"], "verbs": all },
            { "apiGroups": ["networking.k8s.io"], "resources": ["ingresses", "networkpolicies"], "verbs": all },
            { "apiGroups": ["policy"], "resources": ["poddisruptionbudgets"], "verbs": all },
            { "apiGroups": ["autoscaling"], "resources": ["horizontalpodautoscalers"], "verbs": all },
            { "apiGroups": ["coordination.k8s.io"], "resources": ["leases"], "verbs": all },
            { "apiGroups": ["traefik.io"], "resources": ["middlewares"], "verbs": all },
            { "apiGroups": ["cert-manager.io"], "resources": ["certificates"], "verbs": all },
            { "apiGroups": ["keda.sh"], "resources": ["scaledobjects"], "verbs": all },
            { "apiGroups": ["postgresql.cnpg.io"], "resources": ["clusters"], "verbs": all },
        ],
    })
}

fn home(namespaces: &[String]) -> Result<&String, String> {
    namespaces.first().ok_or_else(|| "Give the namespace of the project first".to_string())
}

fn is_of<K: kube::Resource<DynamicType = ()>>(object: &K, project: &Cluster) -> bool {
    object.meta().labels.as_ref().and_then(|l| l.get(PROJECT)) == Some(&project.id)
}

/// Those of this project, and any other in its namespaces: an earlier project there, or the same
/// one in another person's app. Their keys work here too, so they are shown and ended here.
async fn found<K>(client: &Client, project: &Cluster, what: &str) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    let namespaces = project.namespace_list().unwrap_or_default();
    let all = within(what, GRANT, Api::<K>::all(client.clone()).list(&ListParams::default().labels(PROJECT))).await?;
    let here = |o: &K| o.meta().name.as_deref() == Some(ACCOUNT) && o.meta().namespace.as_ref().is_some_and(|n| namespaces.contains(n));
    Ok(all.items.into_iter().filter(|o| is_of(o, project) || here(o)).collect())
}

async fn accounts(client: &Client, project: &Cluster) -> Result<Vec<ServiceAccount>, String> {
    found(client, project, "list deploy accounts").await
}

async fn bindings(client: &Client, project: &Cluster) -> Result<Vec<RoleBinding>, String> {
    found(client, project, "list rights").await
}

pub async fn state(client: &Client, project: &Cluster) -> Result<KeyState, String> {
    let namespaces = project.namespace_list().unwrap_or_default();
    let accounts = accounts(client, project).await?;
    let all = within("list namespaces", GRANT, Api::<Namespace>::all(client.clone()).list(&ListParams::default())).await?;
    let is_open = |n: &Namespace| {
        let level = n.metadata.labels.as_ref().and_then(|l| l.get(POD_SECURITY));
        !level.is_some_and(|level| level == "baseline" || level == "restricted")
    };
    let open = all.items.iter().filter(|n| is_open(n)).filter_map(|n| n.metadata.name.clone()).filter(|n| namespaces.contains(n)).collect();
    Ok(KeyState { until: accounts.into_iter().filter_map(|a| a.metadata.annotations?.remove(UNTIL)).max(), open })
}

/// Accounts and bindings of this project that `keep` does not name.
async fn clean(client: &Client, project: &Cluster, keep: &[String]) -> Result<(), String> {
    for binding in bindings(client, project).await? {
        let namespace = binding.metadata.namespace.unwrap_or_default();
        if !keep.contains(&namespace) {
            let api: Api<RoleBinding> = Api::namespaced(client.clone(), &namespace);
            within("remove rights", GRANT, api.delete(ACCOUNT, &DeleteParams::default())).await?;
        }
    }
    for account in accounts(client, project).await? {
        let namespace = account.metadata.namespace.unwrap_or_default();
        if keep.first() != Some(&namespace) {
            let api: Api<ServiceAccount> = Api::namespaced(client.clone(), &namespace);
            within("remove a deploy account", GRANT, api.delete(ACCOUNT, &DeleteParams::default())).await?;
        }
    }
    Ok(())
}

/// The role is made here when the panel may do that; its own limited account brings it along.
async fn ensure_role(client: &Client) -> Result<(), String> {
    let api: Api<ClusterRole> = Api::all(client.clone());
    match api.patch(ROLE, &PatchParams::apply(MANAGER).force(), &Patch::Apply(role())).await {
        Ok(_) => Ok(()),
        Err(kube::Error::Api(status)) if status.code == 403 => {
            let there = within("read the role of deploy keys", GRANT, api.get_opt(ROLE)).await?;
            there.map(|_| ()).ok_or_else(|| "The role for deploy keys is missing: apply deploy/panel-rbac.yaml again.".to_string())
        }
        Err(e) => Err(format!("Could not set up the role of deploy keys: {e}")),
    }
}

pub async fn create(client: &Client, project: &Cluster, days: i64) -> Result<NewKey, String> {
    let namespaces = project.namespace_list().unwrap_or_default();
    let home = home(&namespaces)?;
    // With its account, the keys that others hold would go on working here.
    let foreign = accounts(client, project).await?.iter().any(|a| !is_of(a, project)) || bindings(client, project).await?.iter().any(|b| !is_of(b, project));
    if foreign {
        return Err("Somebody else made keys for this namespace: an earlier project, or this one in another person's app. End all keys first, then make a new one.".to_string());
    }
    ensure_role(client).await?;
    clean(client, project, &namespaces).await?;

    let params = PatchParams::apply(MANAGER).force();
    let labels = json!({ PROJECT: project.id });
    let accounts: Api<ServiceAccount> = Api::namespaced(client.clone(), home);
    let account = json!({
        "apiVersion": "v1", "kind": "ServiceAccount",
        "metadata": { "name": ACCOUNT, "namespace": home, "labels": labels },
        "automountServiceAccountToken": false,
    });
    within("create a deploy account", GRANT, accounts.patch(ACCOUNT, &params, &Patch::Apply(account))).await?;
    for namespace in &namespaces {
        let api: Api<RoleBinding> = Api::namespaced(client.clone(), namespace);
        let binding = json!({
            "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
            "metadata": { "name": ACCOUNT, "namespace": namespace, "labels": labels },
            "roleRef": { "apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": ROLE },
            "subjects": [{ "kind": "ServiceAccount", "name": ACCOUNT, "namespace": home }],
        });
        within("give the deploy account its rights", GRANT, api.patch(ACCOUNT, &params, &Patch::Apply(binding))).await?;
    }

    let wanted = TokenRequest {
        spec: Some(TokenRequestSpec { expiration_seconds: Some(days * DAY), ..Default::default() }),
        ..Default::default()
    };
    let made = within("make a key", GRANT, accounts.create_token_request(ACCOUNT, &PostParams::default(), &wanted)).await?;
    let status = made.status.unwrap_or_default();
    let (Some(token), Some(until)) = (status.token, status.expiration_timestamp) else {
        return Err("The cluster made no key".to_string());
    };
    Ok(NewKey { token, until: until.0.to_string() })
}

/// Shown on the project's page.
pub async fn remember(client: &Client, project: &Cluster, until: &str) -> Result<(), String> {
    let namespaces = project.namespace_list().unwrap_or_default();
    let accounts: Api<ServiceAccount> = Api::namespaced(client.clone(), home(&namespaces)?);
    // An older key can work longer than this one.
    let before = within("read the deploy account", GRANT, accounts.get(ACCOUNT)).await?.metadata.annotations.and_then(|mut a| a.remove(UNTIL));
    let latest = before.filter(|b| b.as_str() > until).unwrap_or_else(|| until.to_string());
    let note = json!({ "metadata": { "annotations": { UNTIL: latest } } });
    within("note when the key ends", GRANT, accounts.patch(ACCOUNT, &PatchParams::default(), &Patch::Merge(note))).await.map(|_| ())
}

/// A key stops working when its account is gone.
pub async fn end_all(client: &Client, project: &Cluster) -> Result<(), String> {
    clean(client, project, &[]).await
}

pub fn kubeconfig(api: &ApiAddress, project: &Cluster, token: &str) -> Result<String, String> {
    let namespaces = project.namespace_list().unwrap_or_default();
    let mut cluster = json!({ "server": api.url });
    if api.unchecked {
        cluster["insecure-skip-tls-verify"] = json!(true);
    } else if !api.authority.is_empty() {
        let pem: String = api.authority.iter().map(|der| pem(der)).collect();
        cluster["certificate-authority-data"] = json!(STANDARD.encode(pem));
    }
    if let Some(name) = &api.tls_server_name {
        cluster["tls-server-name"] = json!(name);
    }
    let file = json!({
        "apiVersion": "v1", "kind": "Config",
        "clusters": [{ "name": "cluster", "cluster": cluster }],
        "users": [{ "name": "deploy", "user": { "token": token } }],
        "contexts": [{ "name": "deploy", "context": { "cluster": "cluster", "user": "deploy", "namespace": home(&namespaces)? } }],
        "current-context": "deploy",
    });
    serde_norway::to_string(&file).map_err(|e| e.to_string())
}

fn pem(der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines: Vec<&str> = text.as_bytes().chunks(64).filter_map(|line| std::str::from_utf8(line).ok()).collect();
    format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n"))
}

/// Readable by this user only, also when the file was there before.
pub fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path)?;
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        file.write_all(text.as_bytes())
    };
    write().map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/sharing/key.rs"]
mod tests;
