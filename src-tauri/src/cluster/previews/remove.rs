//! Removes a copy completely, and nothing else.

use super::copies::{self, Preview};
use super::setup::middlewares;
use super::GRANT;
use crate::cluster::model::Cluster;
use crate::k8s::rights::{explain, within, ANSWER_WITHIN};
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use k8s_openapi::api::core::v1::{Namespace, PersistentVolume, PersistentVolumeClaim};
use kube::api::{DeleteParams, ListParams, Preconditions};
use kube::{Api, Client};
use serde::Serialize;
use std::time::Duration;

/// A program gets 30 seconds to end, and a volume needs a moment after it.
const GONE_WITHIN: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Volume {
    pub claim: String,
    pub size: String,
    /// The volume behind it. It stays when its kind of storage keeps files.
    pub volume: Option<String>,
    pub stays: bool,
}

#[derive(Debug, Serialize)]
pub struct Removal {
    pub copy: Preview,
    /// Of the namespace. Another one with the same name has another id.
    pub uid: String,
    pub programs: Vec<String>,
    pub volumes: Vec<Volume>,
}

fn names<K: kube::Resource<DynamicType = ()> + Clone>(list: kube::api::ObjectList<K>) -> impl Iterator<Item = String> {
    list.items.into_iter().filter_map(|one| one.meta().name.clone())
}

pub async fn plan(client: &Client, cluster: &Cluster, namespace: &str) -> Result<Removal, String> {
    let (there, copy, _) = copies::find(client, cluster, namespace).await?;
    let all = ListParams::default();
    let (deployments, stateful, daemons) = (Api::<Deployment>::namespaced(client.clone(), namespace), Api::<StatefulSet>::namespaced(client.clone(), namespace), Api::<DaemonSet>::namespaced(client.clone(), namespace));
    let (claims, volumes) = (Api::<PersistentVolumeClaim>::namespaced(client.clone(), namespace), Api::<PersistentVolume>::all(client.clone()));
    let (deployments, stateful, daemons, claims, volumes) = tokio::try_join!(
        within("list programs", GRANT, deployments.list(&all)),
        within("list programs", GRANT, stateful.list(&all)),
        within("list programs", GRANT, daemons.list(&all)),
        within("list volume claims", GRANT, claims.list(&all)),
        within("list volumes", GRANT, volumes.list(&all)),
    )?;
    let volume = |claim: PersistentVolumeClaim| {
        let name = claim.spec.as_ref().and_then(|s| s.volume_name.clone());
        let behind = volumes.items.iter().find(|v| v.metadata.name == name && name.is_some());
        let size = claim.spec.as_ref().and_then(|s| s.resources.as_ref()?.requests.as_ref()?.get("storage")).map(|q| q.0.clone()).unwrap_or_default();
        let stays = behind.and_then(|v| v.spec.as_ref()?.persistent_volume_reclaim_policy.as_deref()) == Some("Retain");
        Volume { claim: claim.metadata.name.unwrap_or_default(), size, volume: name, stays }
    };
    Ok(Removal {
        copy,
        uid: there.metadata.uid.ok_or("The namespace has no id")?,
        programs: names(deployments).chain(names(stateful)).chain(names(daemons)).collect(),
        volumes: claims.items.into_iter().map(volume).collect(),
    })
}

/// Only with the label of a copy, and only the namespace with this id: Kubernetes compares it again
/// while it deletes.
pub async fn start(client: &Client, cluster: &Cluster, namespace: &str, uid: &str) -> Result<(), String> {
    // Somebody may ask again about one that took long and is gone by now.
    if within("read the namespace", GRANT, Api::<Namespace>::all(client.clone()).get_opt(namespace)).await?.is_none() {
        return remove_password(client, namespace).await;
    }
    let (there, _, _) = copies::find(client, cluster, namespace).await?;
    if uid.is_empty() || there.metadata.uid.as_deref() != Some(uid) {
        return Err("Another namespace has this name now. Look again.".to_string());
    }
    let only_this = DeleteParams { preconditions: Some(Preconditions { uid: Some(uid.to_string()), resource_version: None }), ..Default::default() };
    match Api::<Namespace>::all(client.clone()).delete(namespace, &only_this).await {
        Err(kube::Error::Api(status)) if status.code == 404 => {}
        other => other.map(|_| ()).map_err(|e| explain("delete the namespace", GRANT, e))?,
    }
    // Without its password rule Traefik shows nothing at the address, so it is never open.
    remove_password(client, namespace).await
}

pub(super) async fn remove_password(client: &Client, namespace: &str) -> Result<(), String> {
    match tokio::time::timeout(ANSWER_WITHIN, middlewares(client).delete(namespace, &DeleteParams::default())).await {
        Ok(Err(kube::Error::Api(status))) if status.code == 404 => Ok(()),
        Ok(other) => other.map(|_| ()).map_err(|e| explain("remove the password of the copy", GRANT, e)),
        Err(_) => Err("Could not remove the password of the copy: no answer".to_string()),
    }
}

/// `Ok(None)` = it is gone. Otherwise what it still waits for.
pub async fn wait(client: &Client, namespace: &str, uid: &str) -> Result<Option<String>, String> {
    let api: Api<Namespace> = Api::all(client.clone());
    let start = tokio::time::Instant::now();
    loop {
        let there = within("read the namespace", GRANT, api.get_opt(namespace)).await?;
        let Some(there) = there.filter(|n| n.metadata.uid.as_deref() == Some(uid)) else { return Ok(None) };
        if start.elapsed() > GONE_WITHIN {
            let conditions = there.status.and_then(|s| s.conditions).unwrap_or_default();
            return Ok(Some(copies::hanging(&conditions).unwrap_or_else(|| "It is still being removed".to_string())));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
