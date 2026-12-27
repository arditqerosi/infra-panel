//! Services: their ports, and which pods answer behind them. Only reads.

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::rights::{list as list_all, shown};
use k8s_openapi::api::core::v1::{Service, ServicePort};
use k8s_openapi::api::discovery::v1::EndpointSlice;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::Client;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use tauri::State;

const SERVICE_NAME: &str = "kubernetes.io/service-name";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ServicePod {
    /// The pod's name, or an address for an endpoint that somebody entered by hand.
    pub name: String,
    pub ready: bool,
}

#[derive(Debug, Serialize)]
pub struct ServiceInfo {
    pub namespace: String,
    pub name: String,
    /// `ClusterIP`, `Headless`, `NodePort`, `LoadBalancer` or `ExternalName`
    pub kind: String,
    pub addresses: Vec<String>,
    pub ports: Vec<String>,
    pub selector: Option<String>,
    /// `None` = not known, because the endpoint slices could not be read.
    pub pods: Option<Vec<ServicePod>>,
    /// It has a selector, and nobody answers.
    pub problem: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Services {
    /// The ones with a problem first.
    pub services: Vec<ServiceInfo>,
    /// What could not be read; the rest is still shown.
    pub errors: Vec<String>,
}

fn port_text(port: &ServicePort) -> String {
    let mut text = format!("{}/{}", port.protocol.as_deref().unwrap_or("TCP"), port.port);
    match &port.target_port {
        Some(IntOrString::Int(target)) if *target != port.port => text += &format!(" → {target}"),
        Some(IntOrString::String(target)) => text += &format!(" → {target}"),
        _ => {}
    }
    if let Some(node_port) = port.node_port {
        text += &format!(", node port {node_port}");
    }
    match &port.name {
        Some(name) => format!("{text} ({name})"),
        None => text,
    }
}

/// Pods by the namespace and name of their service. A pod is in several slices when the service
/// has IPv4 and IPv6 addresses.
fn pods_by_service(slices: &[EndpointSlice]) -> HashMap<(&str, &str), BTreeMap<String, bool>> {
    let mut out: HashMap<(&str, &str), BTreeMap<String, bool>> = HashMap::new();
    for slice in slices {
        let service = slice.metadata.labels.as_ref().and_then(|l| l.get(SERVICE_NAME));
        let (Some(namespace), Some(service)) = (slice.metadata.namespace.as_deref(), service) else { continue };
        let pods = out.entry((namespace, service)).or_default();
        for endpoint in slice.endpoints.iter().flatten() {
            let name = match &endpoint.target_ref {
                Some(target) if target.name.is_some() => target.name.clone(),
                _ => endpoint.addresses.first().cloned(),
            };
            // A missing condition counts as true. `serving` is the pod's own readiness: `ready` is
            // always true for a service with publishNotReadyAddresses.
            let ready = endpoint
                .conditions
                .as_ref()
                .is_none_or(|c| c.ready.unwrap_or(true) && c.serving.unwrap_or(true));
            *pods.entry(name.unwrap_or_default()).or_insert(true) &= ready;
        }
    }
    out
}

fn problem(pods: &[ServicePod]) -> Option<String> {
    match pods.len() {
        0 => Some("No running pod matches its selector".to_string()),
        _ if pods.iter().any(|p| p.ready) => None,
        1 => Some("Its only pod is not ready".to_string()),
        count => Some(format!("None of its {count} pods is ready")),
    }
}

fn describe(service: Service, pods: Option<Vec<ServicePod>>) -> ServiceInfo {
    let spec = service.spec.unwrap_or_default();
    let kind = spec.type_.unwrap_or_else(|| "ClusterIP".to_string());
    let headless = spec.cluster_ip.as_deref() == Some("None");
    let balancer = service.status.and_then(|s| s.load_balancer).and_then(|lb| lb.ingress).unwrap_or_default();
    let mut addresses: Vec<String> = spec.external_name.into_iter().collect();
    addresses.extend(spec.cluster_ip.filter(|ip| !ip.is_empty() && ip != "None"));
    addresses.extend(balancer.into_iter().filter_map(|i| i.ip.or(i.hostname)));
    let selector = spec.selector.filter(|s| !s.is_empty() && kind != "ExternalName");
    ServiceInfo {
        namespace: service.metadata.namespace.unwrap_or_default(),
        name: service.metadata.name.unwrap_or_default(),
        kind: if headless { "Headless".to_string() } else { kind },
        addresses,
        ports: spec.ports.iter().flatten().map(port_text).collect(),
        problem: selector.as_ref().and_then(|_| problem(pods.as_deref()?)),
        selector: selector.map(|s| s.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", ")),
        pods,
        created_at: service.metadata.creation_timestamp.map(|t| t.0.to_string()),
    }
}

fn build(services: Vec<Service>, slices: Option<&[EndpointSlice]>, namespaces: Option<&[String]>) -> Vec<ServiceInfo> {
    let by_service = slices.map(pods_by_service);
    let mut out: Vec<ServiceInfo> = services
        .into_iter()
        .filter(|s| shown(namespaces, s.metadata.namespace.as_deref()))
        .map(|service| {
            let pods = by_service.as_ref().map(|all| {
                let id = (
                    service.metadata.namespace.as_deref().unwrap_or_default(),
                    service.metadata.name.as_deref().unwrap_or_default(),
                );
                let pods = all.get(&id).into_iter().flatten();
                pods.map(|(name, ready)| ServicePod { name: name.clone(), ready: *ready }).collect()
            });
            describe(service, pods)
        })
        .collect();
    out.sort_by(|a, b| (a.problem.is_none(), &a.namespace, &a.name).cmp(&(b.problem.is_none(), &b.namespace, &b.name)));
    out
}

pub async fn list(client: &Client, namespaces: Option<&[String]>) -> Result<Services, String> {
    let (services, slices) = tokio::join!(
        list_all::<Service>(client, "list services"),
        list_all::<EndpointSlice>(client, "list endpoint slices, so it is not known which pods answer"),
    );
    let mut errors = Vec::new();
    let slices = slices.map_err(|e| errors.push(e)).ok();
    Ok(Services { services: build(services?, slices.as_deref(), namespaces), errors })
}

#[tauri::command]
pub async fn list_services(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Services> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    list(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/services.rs"]
mod tests;
