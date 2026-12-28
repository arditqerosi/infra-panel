//! What has to be known about a cluster before anything can be said about it.

use super::apps::{apps, App, SYSTEM};
use super::domains::Domain;
use crate::k8s::copying::{made_by_postgres, Copied};
use crate::k8s::snapshot::Inputs;
use k8s_openapi::api::core::v1::{Node, PersistentVolume, Service};
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default)]
pub struct Machine {
    pub name: String,
    pub ready: bool,
    pub control: bool,
    pub etcd: bool,
    pub k3s: bool,
    /// Whether an ordinary app may start on it.
    pub open: bool,
    pub cpu: i64,
    pub memory: i64,
    pub cpu_reserved: i64,
    pub memory_reserved: i64,
    /// Of what is reserved: pods that would start on another node.
    pub cpu_moving: i64,
    pub memory_moving: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Backups {
    /// The newest one by `namespace.workload`.
    pub newest: BTreeMap<String, chrono::DateTime<chrono::Utc>>,
    /// `daily` or `weekly`
    pub schedule: Option<String>,
    pub copied: bool,
}

#[derive(Debug, Default)]
pub struct Facts {
    pub machines: Vec<Machine>,
    /// Without Kubernetes' own.
    pub apps: Vec<App>,
    /// CoreDNS, or what else answers for `kube-dns`.
    pub names: Option<App>,
    /// What takes the visitors of the websites.
    pub doors: Vec<App>,
    pub domains: Vec<Domain>,
    /// Budgets that let no pod go although all are fine: `namespace/name`.
    pub stiff_budgets: Vec<(String, String)>,
    pub backups: Backups,
    /// The newest copy of the cluster's own state, when this app can make them.
    pub own_state: Option<Option<chrono::DateTime<chrono::Utc>>>,
    /// The node that this app reaches the cluster through, when there is no other way.
    pub way_in: Option<String>,
    /// Data that is on several servers, or meant to be.
    pub copied: Vec<Copied>,
    pub not_known: Vec<String>,
}

fn has_role(node: &Node, role: &str) -> bool {
    node.metadata.labels.as_ref().is_some_and(|l| l.contains_key(&format!("node-role.kubernetes.io/{role}")))
}

fn machine(node: &Node, inputs: &Inputs, tied: &BTreeSet<(&str, &str)>) -> Machine {
    let name = node.metadata.name.clone().unwrap_or_default();
    let (spec, status) = (node.spec.as_ref(), node.status.as_ref());
    let room = |key: &str, read: fn(&str) -> Option<i64>| {
        status.and_then(|s| s.allocatable.as_ref()).and_then(|a| a.get(key)).and_then(|q| read(&q.0)).unwrap_or_default()
    };
    let mut machine = Machine {
        ready: status.iter().flat_map(|s| s.conditions.iter().flatten()).any(|c| c.type_ == "Ready" && c.status == "True"),
        control: has_role(node, "control-plane") || has_role(node, "master"),
        etcd: has_role(node, "etcd"),
        k3s: status.and_then(|s| s.node_info.as_ref()).is_some_and(|i| i.kubelet_version.contains("+k3s")),
        open: !spec.is_some_and(|s| s.unschedulable == Some(true) || s.taints.iter().flatten().any(|t| t.effect != "PreferNoSchedule")),
        cpu: room("cpu", crate::k8s::quantity::cpu_millis),
        memory: room("memory", crate::k8s::quantity::bytes),
        name,
        ..Default::default()
    };
    for pod in &inputs.pods {
        let over = matches!(pod.status.as_ref().and_then(|s| s.phase.as_deref()), Some("Succeeded" | "Failed"));
        if over || pod.spec.as_ref().and_then(|s| s.node_name.as_deref()) != Some(&machine.name) {
            continue;
        }
        let (cpu, memory) = super::apps::reserved(pod);
        machine.cpu_reserved += cpu;
        machine.memory_reserved += memory;
        let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
        let claims = pod.spec.iter().flat_map(|s| s.volumes.iter().flatten()).filter_map(|v| v.persistent_volume_claim.as_ref());
        let stays = claims.into_iter().any(|c| tied.contains(&(namespace, c.claim_name.as_str())));
        if !stays && !super::apps::runs_on_every_node(pod) {
            machine.cpu_moving += cpu;
            machine.memory_moving += memory;
        }
    }
    machine
}

fn stiff(budget: &PodDisruptionBudget) -> bool {
    budget.status.as_ref().is_some_and(|s| s.expected_pods > Some(0) && s.disruptions_allowed == Some(0) && s.current_healthy >= s.expected_pods)
}

/// What the objects of the cluster tell. Domains, backups and the way in come from elsewhere.
pub fn read(
    inputs: &Inputs,
    namespaces: Option<&[String]>,
    volumes: Result<Vec<PersistentVolume>, String>,
    services: Result<Vec<Service>, String>,
    budgets: Result<Vec<PodDisruptionBudget>, String>,
    copied: Vec<Copied>,
) -> Facts {
    let wanted = |namespace: &str| !SYSTEM.contains(&namespace) && namespaces.is_none_or(|list| list.iter().any(|n| n == namespace));
    let mut not_known = Vec::new();
    let mut told = |what: &str, why: String| not_known.push(format!("{what}: {why}"));
    let volumes = volumes.unwrap_or_else(|why| {
        told("Which data is only on one server", why);
        Vec::new()
    });
    let services = services.unwrap_or_else(|why| {
        told("What takes the visitors", why);
        Vec::new()
    });
    let budgets = budgets.unwrap_or_else(|why| {
        told("Disruption budgets", why);
        Vec::new()
    });

    let all = apps(inputs, &volumes, &copied);
    let tied: BTreeSet<(&str, &str)> = all.iter().flat_map(|a| &a.local).filter_map(|(claim, _)| claim.split_once('/')).collect();
    let names = all.iter().find(|a| a.namespace == "kube-system" && a.labels.get("k8s-app").is_some_and(|l| l == "kube-dns")).cloned();
    let mut doors: Vec<App> = Vec::new();
    for service in &services {
        let Some(spec) = service.spec.as_ref().filter(|s| s.type_.as_deref() == Some("LoadBalancer")) else { continue };
        let Some(selector) = spec.selector.as_ref().filter(|s| !s.is_empty()) else { continue };
        if !spec.ports.iter().flatten().any(|p| matches!(p.port, 80 | 443)) {
            continue;
        }
        let behind = |a: &&App| Some(a.namespace.as_str()) == service.metadata.namespace.as_deref() && selector.iter().all(|(k, v)| a.labels.get(k) == Some(v));
        for app in all.iter().filter(behind) {
            if !doors.iter().any(|d| d.title() == app.title()) {
                doors.push(app.clone());
            }
        }
    }
    let is_door = |a: &App| doors.iter().any(|d| d.title() == a.title() && d.kind == a.kind);
    Facts {
        machines: inputs.nodes.iter().map(|n| machine(n, inputs, &tied)).collect(),
        apps: all.iter().filter(|a| wanted(&a.namespace) && !is_door(a)).cloned().collect(),
        stiff_budgets: budgets
            .iter()
            // This operator moves the main copy away by itself when a server is emptied.
            .filter(|b| stiff(b) && !made_by_postgres(b.metadata.owner_references.as_deref()))
            .filter_map(|b| Some((b.metadata.namespace.clone()?, b.metadata.name.clone()?)))
            .filter(|(namespace, _)| wanted(namespace))
            .collect(),
        names,
        doors,
        copied: copied.into_iter().filter(|c| wanted(&c.namespace)).collect(),
        not_known,
        ..Default::default()
    }
}
