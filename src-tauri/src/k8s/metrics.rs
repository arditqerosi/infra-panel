//! Current CPU and memory from `metrics.k8s.io` (metrics-server), joined with what each pod
//! asked for and may use at most.

use crate::k8s::quantity;
use crate::k8s::snapshot::{pod_workload_id, replicaset_owners, Inputs};
use crate::runtime::model::{ContainerUsage, InstanceUsage, MetricsSnapshot, NodeUsage, VolumeUsage};
use kube::Client;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

async fn get(client: &Client, path: &str) -> Result<Value, String> {
    let request = http::Request::get(path)
        .body(Vec::new())
        .map_err(|e| e.to_string())?;
    tokio::time::timeout(Duration::from_secs(10), client.request::<Value>(request))
        .await
        .map_err(|_| format!("{path}: no answer in 10 s"))?
        .map_err(|e| e.to_string())
}

/// Disk of a node and of the claims that its pods mount.
type Disks = (Option<(i64, i64)>, Vec<VolumeUsage>);

/// From the kubelet's summary. Not every cluster lets the panel read it.
async fn node_disks(client: &Client, node: &str) -> Option<Disks> {
    let summary = tokio::time::timeout(
        Duration::from_secs(4),
        get(client, &format!("/api/v1/nodes/{node}/proxy/stats/summary")),
    )
    .await
    .ok()?
    .ok()?;
    Some(read_disks(&summary))
}

fn read_disks(summary: &Value) -> Disks {
    let figures = |fs: &Value| Some((fs["usedBytes"].as_i64()?, fs["capacityBytes"].as_i64()?));
    let node = figures(&summary["node"]["fs"]);
    let volumes = summary["pods"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|pod| pod["volume"].as_array().into_iter().flatten())
        .filter_map(|volume| {
            let (used, capacity) = figures(volume)?;
            Some(VolumeUsage {
                namespace: volume["pvcRef"]["namespace"].as_str()?.to_string(),
                claim: volume["pvcRef"]["name"].as_str()?.to_string(),
                used,
                capacity,
                on_node_disk: node.is_some_and(|(_, node_capacity)| node_capacity == capacity),
            })
        })
        .collect();
    (node, volumes)
}

pub async fn collect(
    client: &Client,
    inputs: &Inputs,
    namespaces: Option<&[String]>,
) -> MetricsSnapshot {
    let at = chrono::Utc::now().to_rfc3339();
    let wanted = |namespace: &str| namespaces.is_none_or(|list| list.iter().any(|n| n == namespace));

    let capacity: HashMap<String, (Option<i64>, Option<i64>)> = inputs
        .nodes
        .iter()
        .map(|n| {
            let capacity = n.status.as_ref().and_then(|s| s.capacity.as_ref());
            (
                n.metadata.name.clone().unwrap_or_default(),
                (
                    capacity
                        .and_then(|c| c.get("cpu"))
                        .and_then(|q| quantity::cpu_millis(&q.0)),
                    capacity
                        .and_then(|c| c.get("memory"))
                        .and_then(|q| quantity::bytes(&q.0)),
                ),
            )
        })
        .collect();

    let (node_metrics, pod_metrics) = tokio::join!(
        get(client, "/apis/metrics.k8s.io/v1beta1/nodes"),
        get(client, "/apis/metrics.k8s.io/v1beta1/pods"),
    );

    let mut error = None;
    let mut usage: HashMap<String, (Option<i64>, Option<i64>)> = HashMap::new();
    match node_metrics {
        Ok(list) => {
            for item in list["items"].as_array().into_iter().flatten() {
                usage.insert(
                    item["metadata"]["name"].as_str().unwrap_or_default().to_string(),
                    (
                        item["usage"]["cpu"].as_str().and_then(quantity::cpu_millis),
                        item["usage"]["memory"].as_str().and_then(quantity::bytes),
                    ),
                );
            }
        }
        Err(e) => error = Some(format!("No metrics API on this cluster (metrics-server): {e}")),
    }

    let summaries = futures::future::join_all(capacity.keys().map(|node| async move {
        (node.clone(), node_disks(client, node).await.unwrap_or_default())
    }))
    .await;
    let mut disks = HashMap::new();
    let mut volumes: BTreeMap<(String, String), VolumeUsage> = BTreeMap::new();
    for (node, (disk, mounted)) in summaries {
        disks.insert(node, disk);
        // Pods that share a claim each report it.
        volumes.extend(
            mounted.into_iter().filter(|v| wanted(&v.namespace)).map(|v| ((v.namespace.clone(), v.claim.clone()), v)),
        );
    }

    let mut nodes: Vec<NodeUsage> = capacity
        .iter()
        .map(|(name, (cpu_capacity, mem_capacity))| {
            let (cpu, mem) = usage.get(name).copied().unwrap_or((None, None));
            let disk = disks.get(name).copied().flatten();
            NodeUsage {
                name: name.clone(),
                cpu_m: cpu,
                cpu_capacity_m: *cpu_capacity,
                mem_bytes: mem,
                mem_capacity: *mem_capacity,
                disk_used: disk.map(|d| d.0),
                disk_capacity: disk.map(|d| d.1),
                load: None,
            }
        })
        .collect();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));

    let rs_owners = replicaset_owners(&inputs.replicasets);
    let pods: HashMap<(String, String), &k8s_openapi::api::core::v1::Pod> = inputs
        .pods
        .iter()
        .map(|p| {
            (
                (
                    p.metadata.namespace.clone().unwrap_or_default(),
                    p.metadata.name.clone().unwrap_or_default(),
                ),
                p.as_ref(),
            )
        })
        .collect();

    let mut instances = Vec::new();
    match pod_metrics {
        Ok(list) => {
            for item in list["items"].as_array().into_iter().flatten() {
                let namespace = item["metadata"]["namespace"].as_str().unwrap_or_default();
                let name = item["metadata"]["name"].as_str().unwrap_or_default();
                if !wanted(namespace) {
                    continue;
                }
                let containers: Vec<ContainerUsage> = item["containers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| ContainerUsage {
                        name: c["name"].as_str().unwrap_or_default().to_string(),
                        cpu_m: c["usage"]["cpu"].as_str().and_then(quantity::cpu_millis).unwrap_or(0),
                        mem_bytes: c["usage"]["memory"].as_str().and_then(quantity::bytes).unwrap_or(0),
                    })
                    .collect();

                let pod = pods.get(&(namespace.to_string(), name.to_string()));
                // A total only exists when every container declares the value.
                let total = |pick: fn(&k8s_openapi::api::core::v1::Container) -> Option<i64>| {
                    pod.and_then(|p| p.spec.as_ref())
                        .and_then(|spec| spec.containers.iter().map(pick).sum::<Option<i64>>())
                };
                instances.push(InstanceUsage {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    workload_id: pod.map(|p| pod_workload_id(p, &rs_owners)),
                    cpu_m: containers.iter().map(|c| c.cpu_m).sum(),
                    mem_bytes: containers.iter().map(|c| c.mem_bytes).sum(),
                    cpu_request_m: total(|c| resource(c, false, "cpu").and_then(|q| quantity::cpu_millis(&q))),
                    cpu_limit_m: total(|c| resource(c, true, "cpu").and_then(|q| quantity::cpu_millis(&q))),
                    mem_request: total(|c| resource(c, false, "memory").and_then(|q| quantity::bytes(&q))),
                    mem_limit: total(|c| resource(c, true, "memory").and_then(|q| quantity::bytes(&q))),
                    containers,
                });
            }
        }
        Err(e) => {
            error.get_or_insert(format!("No metrics API on this cluster (metrics-server): {e}"));
        }
    }
    instances.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));

    MetricsSnapshot {
        at,
        nodes,
        instances,
        volumes: volumes.into_values().collect(),
        error,
    }
}

fn resource(container: &k8s_openapi::api::core::v1::Container, limit: bool, key: &str) -> Option<String> {
    let resources = container.resources.as_ref()?;
    let map = if limit {
        resources.limits.as_ref()?
    } else {
        resources.requests.as_ref()?
    };
    map.get(key).map(|q| q.0.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_claims_and_leaves_other_volumes_out() {
        let summary = serde_json::json!({
            "node": { "fs": { "usedBytes": 40, "capacityBytes": 100 } },
            "pods": [
                { "volume": [
                    { "name": "data", "usedBytes": 9, "capacityBytes": 10, "pvcRef": { "namespace": "shop", "name": "data" } },
                    { "name": "folder", "usedBytes": 40, "capacityBytes": 100, "pvcRef": { "namespace": "shop", "name": "folder" } },
                    { "name": "tmp", "usedBytes": 1, "capacityBytes": 5 },
                ] },
                {},
            ],
        });
        let (node, volumes) = read_disks(&summary);
        assert_eq!(node, Some((40, 100)));
        assert_eq!(volumes.iter().map(|v| (v.claim.as_str(), v.on_node_disk)).collect::<Vec<_>>(), vec![("data", false), ("folder", true)]);
    }
}
