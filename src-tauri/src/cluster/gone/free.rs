//! Gives a dead server up, so that its apps start elsewhere. In this order: its volumes are kept,
//! its pods are let go, and only then can their claims get an empty volume.

use crate::cluster::new_copies::renew;
use crate::cluster::service::ClusterConn;
use crate::db::DbPool;
use crate::error::map_err;
use crate::k8s::nodes::told;
use crate::k8s::volumes::{keep_volumes, lost_claims, LostClaim};
use k8s_openapi::api::core::v1::{Node, Taint};
use kube::api::{Patch, PatchParams};
use kube::{Api, Client};
use serde_json::json;

/// Tells Kubernetes that the server is off: it then deletes its pods and lets their volumes go.
const OUT_OF_SERVICE: &str = "node.kubernetes.io/out-of-service";
const TRIES: usize = 5;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    // A claim is deleted before it is made again. If the app is closed in between, this still has it.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS cluster_gone_claims (
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            node TEXT NOT NULL,
            claims TEXT NOT NULL,
            PRIMARY KEY (cluster_id, node)
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn unfinished(pool: &DbPool, cluster_id: &str, node: &str) -> Result<Vec<LostClaim>, String> {
    let saved: Option<String> =
        sqlx::query_scalar("SELECT claims FROM cluster_gone_claims WHERE cluster_id = ? AND node = ?").bind(cluster_id).bind(node).fetch_optional(pool).await.map_err(map_err)?;
    saved.map_or(Ok(Vec::new()), |claims| serde_json::from_str(&claims).map_err(map_err))
}

async fn remember(pool: &DbPool, cluster_id: &str, node: &str, claims: &[LostClaim]) -> Result<(), String> {
    sqlx::query("INSERT INTO cluster_gone_claims (cluster_id, node, claims) VALUES (?, ?, ?) ON CONFLICT(cluster_id, node) DO UPDATE SET claims = excluded.claims")
        .bind(cluster_id)
        .bind(node)
        .bind(serde_json::to_string(claims).map_err(map_err)?)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(map_err)
}

async fn forget(pool: &DbPool, cluster_id: &str, node: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM cluster_gone_claims WHERE cluster_id = ? AND node = ?").bind(cluster_id).bind(node).execute(pool).await.map(|_| ()).map_err(map_err)
}

pub(super) fn is_freed(node: &Node) -> bool {
    node.spec.iter().flat_map(|s| s.taints.iter().flatten()).any(|t| t.key == OUT_OF_SERVICE)
}

/// Every other taint stays as it is.
fn changed(taints: Vec<Taint>, out: bool) -> Vec<Taint> {
    let mut taints: Vec<Taint> = taints.into_iter().filter(|t| t.key != OUT_OF_SERVICE).collect();
    if out {
        taints.push(Taint { key: OUT_OF_SERVICE.to_string(), value: Some("nodeshutdown".to_string()), effect: "NoExecute".to_string(), time_added: None });
    }
    taints
}

/// Kubernetes only takes the whole list of taints. With the version it was read in, a change that
/// somebody else made in between is not lost: it is read again.
pub(super) async fn out_of_service(client: &Client, node: &str, out: bool) -> Result<(), String> {
    let nodes = Api::<Node>::all(client.clone());
    let mut tries = 0;
    loop {
        let now = nodes.get(node).await.map_err(told)?;
        let taints = changed(now.spec.and_then(|s| s.taints).unwrap_or_default(), out);
        let patch = json!({ "metadata": { "resourceVersion": now.metadata.resource_version }, "spec": { "taints": taints } });
        tries += 1;
        match nodes.patch(node, &PatchParams::default(), &Patch::Merge(patch)).await {
            Err(kube::Error::Api(status)) if status.code == 409 && tries < TRIES => {}
            result => return result.map(|_| ()).map_err(told),
        }
    }
}

/// Can be done again after it broke off anywhere. Returns the claims that got an empty volume.
pub(super) async fn free(pool: &DbPool, conn: &ClusterConn, node: &str, start_empty: bool) -> Result<Vec<String>, String> {
    let (client, id) = (&conn.client, conn.cluster.id.as_str());
    // Otherwise Kubernetes deletes the old files as soon as the server comes back.
    keep_volumes(client, node).await?;
    let mut claims = unfinished(pool, id, node).await?;
    if start_empty {
        let known = claims.len();
        for lost in lost_claims(client, node).await? {
            if !claims[..known].iter().any(|c| c.is_same(&lost)) {
                claims.push(lost);
            }
        }
        remember(pool, id, node, &claims).await?;
    }
    out_of_service(client, node, true).await?;
    for claim in &claims {
        claim.replace(client).await?;
    }
    forget(pool, id, node).await?;
    renew(client, node).await?;
    Ok(claims.iter().map(LostClaim::name).collect())
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/gone/free.rs"]
mod tests;
