//! A database that copies itself loses one copy with a server that is given up or removed. Its
//! operator would wait for that disk for ever. Without the claim it makes a new copy elsewhere.

use super::gone::claims_of;
use crate::error::map_err;
use crate::k8s::copying::{databases, made_by_postgres, Copied};
use crate::k8s::snapshot::Inputs;
use crate::k8s::volumes::{give_up_claims, held_on, LocalVolume};
use k8s_openapi::api::core::v1::Pod;
use kube::api::{DeleteParams, ListParams, Preconditions};
use kube::{Api, Client};
use std::sync::Arc;

/// Of the claims: those of the databases that `fits` is true for.
fn claims_for(volumes: &[LocalVolume], databases: &[Copied], fits: impl Fn(&Copied) -> bool) -> Vec<String> {
    let of = |volume: &LocalVolume, database: &Copied| {
        let namespace = volume.claim.split_once('/').map(|(namespace, _)| namespace);
        namespace == Some(&database.namespace) && volume.managed_by.as_deref() == Some(&format!("Cluster {}", database.name))
    };
    volumes.iter().filter(|v| databases.iter().any(|d| fits(d) && of(v, d))).map(|v| v.claim.clone()).collect()
}

async fn databases_of(client: &Client, pods: &[Pod]) -> Result<Vec<Copied>, String> {
    databases(client, &Inputs { pods: pods.iter().cloned().map(Arc::new).collect(), ..Default::default() }).await
}

/// Claims on the node of databases whose main copy answers on another server.
pub(super) async fn renewable(client: &Client, node: &str, volumes: &[LocalVolume], pods: &[Pod]) -> Result<Vec<String>, String> {
    Ok(claims_for(volumes, &databases_of(client, pods).await?, |d| d.goes_on_without(node)))
}

/// Claims on a node that still runs, of databases with a complete copy on another one. When the
/// node is emptied, that copy becomes the main one if it has to.
pub(super) async fn copied_elsewhere(client: &Client, node: &str, volumes: &[LocalVolume]) -> Result<Vec<String>, String> {
    let pods = Api::<Pod>::all(client.clone()).list(&ListParams::default()).await.map_err(map_err)?.items;
    Ok(claims_for(volumes, &databases_of(client, &pods).await?, |d| d.on.iter().any(|on| on != node)))
}

/// Can be done again after it broke off anywhere.
pub(super) async fn renew(client: &Client, node: &str) -> Result<(), String> {
    let all = Api::<Pod>::all(client.clone());
    let pods = all.list(&ListParams::default()).await.map_err(map_err)?.items;
    let claims = renewable(client, node, &held_on(client, node).await?, &pods).await?;
    let given_up = give_up_claims(client, node, &claims).await?;
    if given_up.is_empty() {
        return Ok(());
    }
    // A claim only goes away once no pod waits for it.
    for pod in all.list(&ListParams::default()).await.map_err(map_err)?.items {
        let waits = made_by_postgres(pod.metadata.owner_references.as_deref()) && claims_of(&pod).any(|c| given_up.contains(&c));
        let (true, Some(namespace), Some(name)) = (waits, &pod.metadata.namespace, &pod.metadata.name) else { continue };
        let only_this = DeleteParams { preconditions: Some(Preconditions { uid: pod.metadata.uid.clone(), resource_version: None }), ..Default::default() };
        match Api::<Pod>::namespaced(client.clone(), namespace).delete(name, &only_this).await {
            Ok(_) => {}
            // It is gone, or the operator was faster.
            Err(kube::Error::Api(status)) if matches!(status.code, 404 | 409) => {}
            Err(e) => return Err(format!("{namespace}/{name} could not be started again: {e}")),
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/cluster/new_copies.rs"]
mod tests;
