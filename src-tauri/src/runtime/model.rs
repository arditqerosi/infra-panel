//! What every runtime reports, whatever runs underneath (Kubernetes, Docker Compose).

use crate::k8s::gitops::owner::Tool;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Workload {
    /// `Kind/namespace/name`: stable, and what every action takes.
    pub id: String,
    pub kind: String,
    pub namespace: String,
    pub name: String,
    pub desired: i32,
    pub ready: i32,
    pub updated: i32,
    pub available: i32,
    /// `healthy`, `progressing`, `degraded`, `stopped`, `completed`, `failed`, `scheduled`,
    /// `suspended`
    pub status: String,
    pub status_detail: Option<String>,
    pub images: Vec<String>,
    pub restarts: i32,
    pub created_at: Option<String>,
    pub scalable: bool,
    pub restartable: bool,
    pub schedule: Option<String>,
    /// The workload that created this one (a CronJob for its Jobs).
    pub owner: Option<String>,
    pub autoscaler: Option<Autoscaler>,
    /// Argo CD or Flux, when one of them writes this workload from git.
    pub managed_by: Option<Tool>,
    pub instances: Vec<Instance>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Autoscaler {
    /// `KEDA` or `HPA`
    pub kind: String,
    pub name: String,
    pub min: Option<i32>,
    pub max: Option<i32>,
    pub current: Option<i32>,
    pub desired: Option<i32>,
    pub paused: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub namespace: String,
    pub status: String,
    pub ready: bool,
    pub restarts: i32,
    pub node: Option<String>,
    pub ip: Option<String>,
    pub started_at: Option<String>,
    pub containers: Vec<ContainerInfo>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ContainerInfo {
    pub name: String,
    pub image: String,
    pub ready: bool,
    pub restarts: i32,
    pub state: String,
    pub cpu_request_m: Option<i64>,
    pub cpu_limit_m: Option<i64>,
    pub mem_request: Option<i64>,
    pub mem_limit: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct EventInfo {
    /// `Normal` or `Warning`
    pub kind: String,
    pub reason: String,
    pub message: String,
    pub object_kind: String,
    pub object_name: String,
    pub namespace: String,
    pub count: i32,
    pub at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct NodeInfo {
    pub name: String,
    pub ready: bool,
    /// What it is short of: `memory`, `disk`, `processes`.
    pub pressure: Vec<String>,
    pub schedulable: bool,
    pub roles: Vec<String>,
    pub version: String,
    pub cpu_capacity_m: Option<i64>,
    pub mem_capacity: Option<i64>,
    /// What its pods asked for. Kubernetes places pods by this, not by what they use.
    pub cpu_requested_m: i64,
    pub mem_requested: i64,
    /// `key=value: effect`; a pod must tolerate it to run there.
    pub taints: Vec<String>,
    pub system: String,
    pub pods: i32,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub at: String,
    pub workloads: Vec<Workload>,
    pub events: Vec<EventInfo>,
    pub nodes: Vec<NodeInfo>,
    pub namespaces: Vec<String>,
    /// What could not be watched (missing permission, API not installed).
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MetricsSnapshot {
    pub at: String,
    pub nodes: Vec<NodeUsage>,
    pub instances: Vec<InstanceUsage>,
    pub volumes: Vec<VolumeUsage>,
    pub error: Option<String>,
}

/// A claim that a running pod mounts.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VolumeUsage {
    pub namespace: String,
    pub claim: String,
    pub used: i64,
    pub capacity: i64,
    /// It lies on the node's own disk, so these are the node's figures.
    pub on_node_disk: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct NodeUsage {
    pub name: String,
    pub cpu_m: Option<i64>,
    pub cpu_capacity_m: Option<i64>,
    pub mem_bytes: Option<i64>,
    pub mem_capacity: Option<i64>,
    pub disk_used: Option<i64>,
    pub disk_capacity: Option<i64>,
    pub load: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InstanceUsage {
    pub namespace: String,
    pub name: String,
    pub workload_id: Option<String>,
    pub cpu_m: i64,
    pub mem_bytes: i64,
    pub cpu_request_m: Option<i64>,
    pub cpu_limit_m: Option<i64>,
    pub mem_request: Option<i64>,
    pub mem_limit: Option<i64>,
    pub containers: Vec<ContainerUsage>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ContainerUsage {
    pub name: String,
    pub cpu_m: i64,
    pub mem_bytes: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LogTarget {
    /// A pod, or a container id on a Compose server.
    pub instance: String,
    pub namespace: Option<String>,
    pub container: Option<String>,
    pub tail: Option<i64>,
    #[serde(default)]
    pub previous: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ShellTarget {
    pub instance: String,
    pub namespace: Option<String>,
    pub container: Option<String>,
    pub cols: u16,
    pub rows: u16,
}

/// The three parts of a workload id.
pub fn split_id(id: &str) -> Result<(&str, &str, &str), String> {
    let mut parts = id.splitn(3, '/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(kind), Some(namespace), Some(name)) if !kind.is_empty() && !name.is_empty() => {
            Ok((kind, namespace, name))
        }
        _ => Err(format!("Bad workload id: {id}")),
    }
}

pub fn workload_id(kind: &str, namespace: &str, name: &str) -> String {
    format!("{kind}/{namespace}/{name}")
}
