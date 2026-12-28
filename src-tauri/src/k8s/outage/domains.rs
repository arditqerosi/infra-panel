//! Where the domains of a cluster's websites point.

use crate::cluster::setup::repository as setups;
use crate::db::DbPool;
use crate::server::model::Server;
use futures::StreamExt;
use k8s_openapi::api::core::v1::Node;
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

const ANSWER_WITHIN: Duration = Duration::from_secs(5);
const AT_ONCE: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub struct Domain {
    pub host: String,
    /// The nodes behind its addresses. `None` = at least one address is not a node: a load
    /// balancer or a service such as Cloudflare is in front.
    pub nodes: Option<BTreeSet<String>>,
}

async fn addresses(name: &str) -> Vec<IpAddr> {
    if let Ok(address) = name.parse() {
        return vec![address];
    }
    match tokio::time::timeout(ANSWER_WITHIN, tokio::net::lookup_host((name, 443))).await {
        Ok(Ok(found)) => found.map(|a| a.ip()).collect(),
        _ => Vec::new(),
    }
}

/// Every address that is known to be a node. A node often knows only its private address, so the
/// saved servers tell the public ones.
pub async fn known(pool: &DbPool, cluster_id: &str, nodes: &[Arc<Node>]) -> (HashMap<IpAddr, String>, HashMap<String, String>) {
    let mut of_address: HashMap<IpAddr, String> = HashMap::new();
    for node in nodes {
        let Some(name) = &node.metadata.name else { continue };
        for address in node.status.iter().flat_map(|s| s.addresses.iter().flatten()) {
            if let Ok(ip) = address.address.parse() {
                of_address.insert(ip, name.clone());
            }
        }
    }
    let made = setups::find(pool, cluster_id).await.ok().flatten().map(|s| s.nodes).unwrap_or_default();
    let mut of_server: HashMap<String, String> = HashMap::new();
    let saved = sqlx::query_as::<_, Server>("SELECT * FROM servers").fetch_all(pool).await.unwrap_or_default();
    let looked: Vec<(Server, Vec<IpAddr>)> = futures::stream::iter(saved)
        .map(|server| async move {
            let found = addresses(&server.host).await;
            (server, found)
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    for (server, ips) in looked {
        let by_setup = made.iter().find(|n| n.server_id == server.id).and_then(|n| n.address.parse::<IpAddr>().ok());
        let node = by_setup.iter().chain(&ips).find_map(|ip| of_address.get(ip).cloned());
        if let Some(node) = node {
            for ip in ips {
                of_address.insert(ip, node.clone());
            }
            of_server.insert(server.id, node);
        }
    }
    (of_address, of_server)
}

pub async fn look_up(hosts: BTreeSet<String>, known: &HashMap<IpAddr, String>) -> Vec<Domain> {
    let looked = futures::stream::iter(hosts.into_iter().filter(|h| !h.contains('*') && h.contains('.'))).map(|host| async move {
        let found = addresses(&host).await;
        // One that leads nowhere is news for the page of the websites, not for this one.
        (!found.is_empty()).then(|| Domain { nodes: found.iter().map(|ip| known.get(ip).cloned()).collect(), host })
    });
    let mut all: Vec<Domain> = looked.buffer_unordered(AT_ONCE).filter_map(|d| async { d }).collect().await;
    all.sort_by(|a, b| a.host.cmp(&b.host));
    all
}
