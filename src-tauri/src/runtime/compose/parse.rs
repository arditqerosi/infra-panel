//! What `docker` and the server's own tools print, read into the app's models.

use crate::k8s::quantity;
use crate::runtime::model::{
    workload_id, ContainerInfo, ContainerUsage, Instance, InstanceUsage, NodeUsage, Workload,
};
use crate::ssh::shell_quote;
use std::collections::BTreeMap;

pub(super) const PS_FORMAT: &str = r#"{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Label "com.docker.compose.project"}}\t{{.Label "com.docker.compose.service"}}\t{{.Label "com.docker.compose.project.working_dir"}}\t{{.Label "com.docker.compose.project.config_files"}}"#;
const STATS_FORMAT: &str = r#"{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}"#;

pub fn stats_command() -> String {
    format!("docker stats --no-stream --format {}", shell_quote(STATS_FORMAT))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: String,
    pub service: String,
    pub working_dir: String,
    pub config_files: String,
}

impl Container {
    pub fn workload_id(&self) -> String {
        if self.project.is_empty() {
            workload_id("Container", "", &self.name)
        } else {
            workload_id("ComposeService", &self.project, &self.service)
        }
    }

    fn running(&self) -> bool {
        self.state == "running"
    }
}

pub fn parse_ps(output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            (fields.len() >= 9 && !fields[0].is_empty()).then(|| Container {
                id: fields[0].to_string(),
                name: fields[1].to_string(),
                image: fields[2].to_string(),
                state: fields[3].to_string(),
                status: fields[4].to_string(),
                project: fields[5].to_string(),
                service: fields[6].to_string(),
                working_dir: fields[7].to_string(),
                config_files: fields[8].trim().to_string(),
            })
        })
        .collect()
}

pub fn workloads_from(containers: &[Container]) -> Vec<Workload> {
    let mut groups: BTreeMap<String, Vec<&Container>> = BTreeMap::new();
    for container in containers {
        groups.entry(container.workload_id()).or_default().push(container);
    }

    groups
        .into_iter()
        .map(|(id, members)| {
            let first = members[0];
            let compose = !first.project.is_empty();
            let instances: Vec<Instance> = members
                .iter()
                .map(|c| Instance {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    namespace: c.project.clone(),
                    status: c.status.clone(),
                    ready: c.running() && !c.status.contains("unhealthy"),
                    containers: vec![ContainerInfo {
                        name: c.name.clone(),
                        image: c.image.clone(),
                        ready: c.running(),
                        state: c.state.clone(),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .collect();
            let desired = instances.len() as i32;
            let ready = instances.iter().filter(|i| i.ready).count() as i32;
            let (status, detail) = if ready == desired {
                ("healthy", None)
            } else if ready == 0 {
                ("stopped", Some(first.status.clone()))
            } else {
                ("degraded", Some(format!("{ready} of {desired} running")))
            };
            Workload {
                id,
                kind: if compose { "ComposeService" } else { "Container" }.to_string(),
                namespace: first.project.clone(),
                name: if compose { first.service.clone() } else { first.name.clone() },
                desired,
                ready,
                updated: desired,
                available: ready,
                status: status.to_string(),
                status_detail: detail,
                images: vec![first.image.clone()],
                scalable: compose,
                restartable: true,
                instances,
                ..Default::default()
            }
        })
        .collect()
}

/// `12.5%` of one core → millicores.
fn cpu_from_percent(value: &str) -> i64 {
    value
        .trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .map(|percent| (percent * 10.0).round() as i64)
        .unwrap_or(0)
}

/// Docker writes `123.4MiB`, `1.9GiB`, `512kB`, `0B`.
fn docker_bytes(value: &str) -> Option<i64> {
    let value = value.trim();
    let normal = if let Some(number) = value.strip_suffix("iB") {
        format!("{number}i")
    } else if let Some(number) = value.strip_suffix("kB") {
        format!("{number}k")
    } else if let Some(number) = value.strip_suffix('B') {
        number.to_string()
    } else {
        value.to_string()
    };
    quantity::bytes(&normal)
}

pub fn parse_stats(output: &str, containers: &[Container]) -> Vec<InstanceUsage> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let (used, limit) = fields[2].split_once('/').unwrap_or((fields[2], ""));
            let container = containers.iter().find(|c| c.name == fields[0]);
            let cpu_m = cpu_from_percent(fields[1]);
            let mem_bytes = docker_bytes(used).unwrap_or(0);
            Some(InstanceUsage {
                namespace: container.map(|c| c.project.clone()).unwrap_or_default(),
                name: fields[0].to_string(),
                workload_id: container.map(Container::workload_id),
                cpu_m,
                mem_bytes,
                mem_limit: docker_bytes(limit),
                containers: vec![ContainerUsage {
                    name: fields[0].to_string(),
                    cpu_m,
                    mem_bytes,
                }],
                ..Default::default()
            })
        })
        .collect()
}

/// The first line of `/proc/stat`, as (busy, total) jiffies.
fn cpu_sample(line: &str) -> Option<(f64, f64)> {
    let values: Vec<f64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let total: f64 = values.iter().sum();
    let idle = values[3] + values.get(4).copied().unwrap_or(0.0);
    Some((total - idle, total))
}

/// Reads the output of `HOST_COMMAND`.
pub fn parse_host(name: &str, output: &str) -> NodeUsage {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let cores = lines.first().and_then(|l| l.parse::<f64>().ok());
    let load = lines.get(1).and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok());
    let mem_total = lines.get(2).and_then(|l| l.parse::<i64>().ok());
    let mem_available = lines.get(3).and_then(|l| l.parse::<i64>().ok());
    let disk: Vec<&str> = lines.get(4).map(|l| l.split_whitespace().collect()).unwrap_or_default();
    let busy = match (
        lines.get(5).and_then(|l| cpu_sample(l)),
        lines.get(6).and_then(|l| cpu_sample(l)),
    ) {
        (Some((busy_a, total_a)), Some((busy_b, total_b))) if total_b > total_a => {
            Some((busy_b - busy_a) / (total_b - total_a))
        }
        _ => None,
    };

    NodeUsage {
        name: name.to_string(),
        cpu_m: cores.zip(busy).map(|(cores, busy)| (cores * busy * 1000.0).round() as i64),
        cpu_capacity_m: cores.map(|c| (c * 1000.0) as i64),
        mem_bytes: mem_total.zip(mem_available).map(|(total, available)| (total - available) * 1024),
        mem_capacity: mem_total.map(|kb| kb * 1024),
        disk_used: disk.get(2).and_then(|v| v.parse::<i64>().ok()).map(|kb| kb * 1024),
        disk_capacity: disk.get(1).and_then(|v| v.parse::<i64>().ok()).map(|kb| kb * 1024),
        load,
    }
}

pub(crate) const HOST_COMMAND: &str = "nproc; cat /proc/loadavg; awk '/^MemTotal:/ {print $2}' /proc/meminfo; awk '/^MemAvailable:/ {print $2}' /proc/meminfo; df -Pk / | tail -1; head -1 /proc/stat; sleep 0.5; head -1 /proc/stat";
