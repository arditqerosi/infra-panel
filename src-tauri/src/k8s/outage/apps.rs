//! The running pods, by what made them, with where they run and which data they have there.

use crate::k8s::copying::{Copied, Way};
use crate::k8s::quantity;
use crate::k8s::snapshot::{replicaset_owners, Inputs};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::core::v1::{PersistentVolume, Pod};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use std::collections::{BTreeMap, BTreeSet};

/// Kubernetes' own parts are not the person's to change. The two that matter are looked at apart.
pub const SYSTEM: &[&str] = &["kube-system", "kube-public", "kube-node-lease"];

#[derive(Debug, Clone, PartialEq)]
pub enum Scaler {
    Hpa(String),
    Keda(String),
}

#[derive(Debug, Clone, Default)]
pub struct App {
    pub namespace: String,
    pub name: String,
    /// `Deployment`, `StatefulSet`, the kind of an operator's object, or `Pod` when nothing made it.
    pub kind: String,
    pub desired: usize,
    /// Running pods by node.
    pub on: BTreeMap<String, usize>,
    /// Claims on the disk of one node: `(claim, node)`.
    pub local: BTreeSet<(String, String)>,
    pub selector: BTreeMap<String, String>,
    pub labels: BTreeMap<String, String>,
    pub scaler: Option<Scaler>,
    /// Another complete copy of its data takes over when one is lost.
    pub copies_itself: bool,
}

impl App {
    pub fn title(&self) -> String {
        format!("{}/{}", self.namespace, self.name)
    }

    pub fn copies(&self) -> usize {
        self.on.values().sum()
    }

    pub fn only_on(&self, node: &str) -> bool {
        self.on.len() == 1 && self.on.contains_key(node)
    }

    /// Whether Kubernetes starts its pods on another node by itself. The pods of a StatefulSet
    /// wait until somebody says that the server is really gone.
    pub fn moves(&self) -> bool {
        !matches!(self.kind.as_str(), "StatefulSet" | "Pod")
    }
}

fn controller(pod: &Pod) -> Option<&OwnerReference> {
    pod.metadata.owner_references.iter().flatten().find(|o| o.controller == Some(true))
}

pub fn is_up(pod: &Pod) -> bool {
    let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
    pod.metadata.deletion_timestamp.is_none() && matches!(phase, Some("Running"))
}

/// The one node that a volume can be used on.
fn node_of(volume: &PersistentVolume, hosts: &BTreeMap<String, String>) -> Option<String> {
    hosts.iter().find(|(host, _)| crate::k8s::volumes::bound_to(volume, host)).map(|(_, node)| node.clone())
}

/// What the pod reserved, as `(cpu in thousandths, memory in bytes)`.
pub fn reserved(pod: &Pod) -> (i64, i64) {
    let containers = pod.spec.iter().flat_map(|s| &s.containers);
    let requests = containers.filter_map(|c| c.resources.as_ref()?.requests.as_ref());
    requests.fold((0, 0), |(cpu, memory), of| {
        let read = |key: &str, read: fn(&str) -> Option<i64>| of.get(key).and_then(|q| read(&q.0)).unwrap_or_default();
        (cpu + read("cpu", quantity::cpu_millis), memory + read("memory", quantity::bytes))
    })
}

pub fn runs_on_every_node(pod: &Pod) -> bool {
    controller(pod).is_some_and(|o| o.kind == "DaemonSet") || pod.metadata.annotations.as_ref().is_some_and(|a| a.contains_key("kubernetes.io/config.mirror"))
}

fn scaler_of(inputs: &Inputs, namespace: &str, kind: &str, name: &str) -> Option<Scaler> {
    let keda = inputs.scaled_objects.iter().find(|o| {
        let target = &o.data["spec"]["scaleTargetRef"];
        o.metadata.namespace.as_deref() == Some(namespace) && target["name"] == name && target["kind"].as_str().unwrap_or("Deployment") == kind
    });
    if let Some(name) = keda.and_then(|o| o.metadata.name.clone()) {
        return Some(Scaler::Keda(name));
    }
    let aims = |h: &HorizontalPodAutoscaler| {
        h.metadata.namespace.as_deref() == Some(namespace) && h.spec.scale_target_ref.kind == kind && h.spec.scale_target_ref.name == name
    };
    inputs.hpas.iter().find(|h| aims(h)).and_then(|h| h.metadata.name.clone()).map(Scaler::Hpa)
}

pub fn apps(inputs: &Inputs, volumes: &[PersistentVolume], copied: &[Copied]) -> Vec<App> {
    let owners = replicaset_owners(&inputs.replicasets);
    let hosts: BTreeMap<String, String> = inputs
        .nodes
        .iter()
        .filter_map(|n| {
            let name = n.metadata.name.clone()?;
            Some((n.metadata.labels.as_ref().and_then(|l| l.get("kubernetes.io/hostname").cloned()).unwrap_or_else(|| name.clone()), name))
        })
        .collect();
    let mut tied: BTreeMap<(String, String), String> = BTreeMap::new();
    // One that its claim let go still has the name of it: such a volume is kept when a server is given up.
    let released = |v: &PersistentVolume| v.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Released");
    for volume in volumes.iter().filter(|v| !released(v)) {
        let held = volume.spec.as_ref().and_then(|s| s.claim_ref.as_ref());
        if let (Some(held), Some(node)) = (held, node_of(volume, &hosts)) {
            tied.insert((held.namespace.clone().unwrap_or_default(), held.name.clone().unwrap_or_default()), node);
        }
    }
    // A copied volume that has one copy left, or never had more, is like a disk of that server.
    for volume in copied.iter().filter(|c| c.way == Way::Longhorn && !c.survives()) {
        if let Some(node) = volume.on.first() {
            tied.insert((volume.namespace.clone(), volume.name.clone()), node.clone());
        }
    }
    let mut found: BTreeMap<(String, String, String), App> = BTreeMap::new();
    for pod in inputs.pods.iter().filter(|p| is_up(p) && !runs_on_every_node(p)) {
        let namespace = pod.metadata.namespace.clone().unwrap_or_default();
        let (kind, name) = match controller(pod) {
            // It ends by itself, and a Job starts its pod again elsewhere.
            Some(owner) if owner.kind == "Job" => continue,
            Some(owner) if owner.kind == "ReplicaSet" => match owners.get(&(namespace.clone(), owner.name.clone())) {
                Some(deployment) => ("Deployment".to_string(), deployment.clone()),
                None => (owner.kind.clone(), owner.name.clone()),
            },
            Some(owner) => (owner.kind.clone(), owner.name.clone()),
            None => ("Pod".to_string(), pod.metadata.name.clone().unwrap_or_default()),
        };
        let app = found.entry((namespace.clone(), kind.clone(), name.clone())).or_insert_with(|| App {
            scaler: scaler_of(inputs, &namespace, &kind, &name),
            labels: pod.metadata.labels.clone().unwrap_or_default(),
            namespace: namespace.clone(),
            name,
            kind,
            ..Default::default()
        });
        let spec = pod.spec.as_ref();
        if let Some(node) = spec.and_then(|s| s.node_name.clone()) {
            *app.on.entry(node).or_default() += 1;
        }
        for claim in spec.and_then(|s| s.volumes.as_ref()).into_iter().flatten().filter_map(|v| v.persistent_volume_claim.as_ref()) {
            if let Some(node) = tied.get(&(namespace.clone(), claim.claim_name.clone())) {
                app.local.insert((format!("{namespace}/{}", claim.claim_name), node.clone()));
            }
        }
    }
    let same = |meta: &kube::api::ObjectMeta, app: &App| meta.namespace.as_deref() == Some(&app.namespace) && meta.name.as_deref() == Some(&app.name);
    for app in found.values_mut() {
        app.desired = app.copies();
        // A copy that runs and is not complete does not help.
        if let Some(database) = copied.iter().find(|c| c.is_of(app) && !c.on.is_empty()) {
            app.on.retain(|node, _| database.on.contains(node));
            app.local.retain(|(_, node)| database.on.contains(node));
            app.copies_itself = database.survives();
        }
        let (replicas, selector) = match app.kind.as_str() {
            "Deployment" => match inputs.deployments.iter().find(|d| same(&d.metadata, app)).map(|d| &d.spec) {
                Some(spec) => (spec.replicas, spec.selector.match_labels.clone()),
                None => continue,
            },
            "StatefulSet" => match inputs.statefulsets.iter().find(|s| same(&s.metadata, app)).map(|s| &s.spec) {
                Some(spec) => (spec.replicas, spec.selector.match_labels.clone()),
                None => continue,
            },
            _ => continue,
        };
        app.desired = usize::try_from(replicas.unwrap_or(1)).unwrap_or_default();
        app.selector = selector.unwrap_or_default();
    }
    found.into_values().collect()
}
