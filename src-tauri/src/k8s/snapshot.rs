//! Turns raw Kubernetes objects into the panel's workload list.

use crate::k8s::{gitops, quantity};
use crate::runtime::model::{
    workload_id, Autoscaler, ContainerInfo, EventInfo, Instance, NodeInfo, Snapshot, Workload,
};
use k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{Event, Node, Pod, PodSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
use kube::api::DynamicObject;
use kube::Resource;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

pub const KEDA_PAUSED_REPLICAS: &str = "autoscaling.keda.sh/paused-replicas";
pub const KEDA_PAUSED: &str = "autoscaling.keda.sh/paused";
pub const HPA_PAUSED_MIN: &str = "infra-panel/paused-min";
pub const HPA_PAUSED_MAX: &str = "infra-panel/paused-max";

const MAX_EVENTS: usize = 200;

/// Pod states that mean "this will not fix itself by waiting".
const FAILING: [&str; 9] = [
    "CrashLoopBackOff",
    "ImagePullBackOff",
    "ErrImagePull",
    "Error",
    "OOMKilled",
    "CreateContainerConfigError",
    "CreateContainerError",
    "InvalidImageName",
    "RunContainerError",
];

#[derive(Default)]
pub struct Inputs {
    pub deployments: Vec<Arc<Deployment>>,
    pub statefulsets: Vec<Arc<StatefulSet>>,
    pub daemonsets: Vec<Arc<DaemonSet>>,
    pub replicasets: Vec<Arc<ReplicaSet>>,
    pub jobs: Vec<Arc<Job>>,
    pub cronjobs: Vec<Arc<CronJob>>,
    pub pods: Vec<Arc<Pod>>,
    pub nodes: Vec<Arc<Node>>,
    pub events: Vec<Arc<Event>>,
    pub hpas: Vec<Arc<HorizontalPodAutoscaler>>,
    pub scaled_objects: Vec<Arc<DynamicObject>>,
}

impl Inputs {
    /// Without what runs in these namespaces.
    pub fn without(mut self, namespaces: &BTreeSet<String>) -> Self {
        fn drop<K: Resource>(all: &mut Vec<Arc<K>>, namespaces: &BTreeSet<String>) {
            all.retain(|one| !one.meta().namespace.as_ref().is_some_and(|namespace| namespaces.contains(namespace)));
        }
        drop(&mut self.deployments, namespaces);
        drop(&mut self.statefulsets, namespaces);
        drop(&mut self.daemonsets, namespaces);
        drop(&mut self.replicasets, namespaces);
        drop(&mut self.jobs, namespaces);
        drop(&mut self.cronjobs, namespaces);
        drop(&mut self.pods, namespaces);
        drop(&mut self.events, namespaces);
        drop(&mut self.hpas, namespaces);
        drop(&mut self.scaled_objects, namespaces);
        self
    }
}

fn time(value: &Option<Time>) -> Option<String> {
    value.as_ref().map(|t| t.0.to_string())
}

fn ns(meta: &ObjectMeta) -> String {
    meta.namespace.clone().unwrap_or_default()
}

fn name(meta: &ObjectMeta) -> String {
    meta.name.clone().unwrap_or_default()
}

fn images(spec: Option<&PodSpec>) -> Vec<String> {
    spec.map(|s| s.containers.iter().filter_map(|c| c.image.clone()).collect())
        .unwrap_or_default()
}

fn owner(meta: &ObjectMeta, kind: &str) -> Option<String> {
    meta.owner_references
        .as_ref()?
        .iter()
        .find(|o| o.kind == kind)
        .map(|o| o.name.clone())
}

/// The status column `kubectl get pods` shows, and whether every container is ready.
pub fn pod_status(pod: &Pod) -> (String, bool) {
    let status = pod.status.as_ref();
    let containers = status
        .and_then(|s| s.container_statuses.as_ref())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let ready = !containers.is_empty() && containers.iter().all(|c| c.ready);

    if pod.metadata.deletion_timestamp.is_some() {
        return ("Terminating".to_string(), false);
    }

    for init in status
        .and_then(|s| s.init_container_statuses.as_ref())
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let state = init.state.as_ref();
        let done = state
            .and_then(|s| s.terminated.as_ref())
            .is_some_and(|t| t.exit_code == 0);
        // A sidecar (restartable init container) stays running: that is its normal state.
        let running_sidecar = state.and_then(|s| s.running.as_ref()).is_some() && init.started == Some(true);
        if done || running_sidecar {
            continue;
        }
        let reason = state
            .and_then(|s| s.waiting.as_ref().and_then(|w| w.reason.clone()))
            .or_else(|| state.and_then(|s| s.terminated.as_ref().and_then(|t| t.reason.clone())))
            .unwrap_or_else(|| "Running".to_string());
        return (format!("Init:{reason}"), false);
    }

    for container in containers {
        if let Some(state) = &container.state {
            if let Some(reason) = state.waiting.as_ref().and_then(|w| w.reason.clone()) {
                return (reason, false);
            }
            if let Some(terminated) = &state.terminated {
                let phase = status.and_then(|s| s.phase.as_deref());
                if phase != Some("Succeeded") {
                    return (
                        terminated
                            .reason
                            .clone()
                            .unwrap_or_else(|| format!("ExitCode:{}", terminated.exit_code)),
                        false,
                    );
                }
            }
        }
    }

    let phase = status
        .and_then(|s| s.reason.clone().or_else(|| s.phase.clone()))
        .unwrap_or_else(|| "Unknown".to_string());
    match phase.as_str() {
        "Running" if !ready => ("NotReady".to_string(), false),
        "Succeeded" => ("Completed".to_string(), false),
        _ => (phase, ready),
    }
}

fn instance(pod: &Pod) -> Instance {
    let (status, ready) = pod_status(pod);
    let pod_status = pod.status.as_ref();
    let statuses = pod_status
        .and_then(|s| s.container_statuses.as_ref())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let containers: Vec<ContainerInfo> = pod
        .spec
        .as_ref()
        .map(|spec| {
            spec.containers
                .iter()
                .map(|c| {
                    let live = statuses.iter().find(|s| s.name == c.name);
                    let state = live.and_then(|s| s.state.as_ref());
                    let state_name = match state {
                        Some(s) if s.running.is_some() => "running".to_string(),
                        Some(s) if s.waiting.is_some() => s
                            .waiting
                            .as_ref()
                            .and_then(|w| w.reason.clone())
                            .unwrap_or_else(|| "waiting".to_string()),
                        Some(s) if s.terminated.is_some() => s
                            .terminated
                            .as_ref()
                            .and_then(|t| t.reason.clone())
                            .unwrap_or_else(|| "terminated".to_string()),
                        _ => "unknown".to_string(),
                    };
                    let resources = c.resources.as_ref();
                    let requests = resources.and_then(|r| r.requests.as_ref());
                    let limits = resources.and_then(|r| r.limits.as_ref());
                    ContainerInfo {
                        name: c.name.clone(),
                        image: c.image.clone().unwrap_or_default(),
                        ready: live.is_some_and(|s| s.ready),
                        restarts: live.map(|s| s.restart_count).unwrap_or(0),
                        state: state_name,
                        cpu_request_m: requests
                            .and_then(|r| r.get("cpu"))
                            .and_then(|q| quantity::cpu_millis(&q.0)),
                        cpu_limit_m: limits
                            .and_then(|r| r.get("cpu"))
                            .and_then(|q| quantity::cpu_millis(&q.0)),
                        mem_request: requests
                            .and_then(|r| r.get("memory"))
                            .and_then(|q| quantity::bytes(&q.0)),
                        mem_limit: limits
                            .and_then(|r| r.get("memory"))
                            .and_then(|q| quantity::bytes(&q.0)),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    Instance {
        id: format!("{}/{}", ns(&pod.metadata), name(&pod.metadata)),
        name: name(&pod.metadata),
        namespace: ns(&pod.metadata),
        status,
        ready,
        restarts: containers.iter().map(|c| c.restarts).sum(),
        node: pod.spec.as_ref().and_then(|s| s.node_name.clone()),
        ip: pod_status.and_then(|s| s.pod_ip.clone()),
        started_at: pod_status.and_then(|s| time(&s.start_time)),
        containers,
    }
}

/// The sum of the requests of the pods on a node that have not ended.
fn requested(pods: &[Arc<Pod>], node: &str, key: &str, read: fn(&str) -> Option<i64>) -> i64 {
    let of = |c: &k8s_openapi::api::core::v1::Container| c.resources.as_ref()?.requests.as_ref()?.get(key).and_then(|q| read(&q.0));
    pods.iter()
        .filter(|p| !matches!(p.status.as_ref().and_then(|s| s.phase.as_deref()), Some("Succeeded" | "Failed")))
        .filter_map(|p| p.spec.as_ref().filter(|s| s.node_name.as_deref() == Some(node)))
        .map(|spec| {
            let run: i64 = spec.containers.iter().filter_map(of).sum();
            // They run before the others, so only a bigger one counts.
            let start = spec.init_containers.iter().flatten().filter_map(of).max().unwrap_or(0);
            run.max(start)
        })
        .sum()
}

/// The id of the workload a pod belongs to.
pub fn pod_workload_id(pod: &Pod, replicasets: &HashMap<(String, String), String>) -> String {
    let namespace = ns(&pod.metadata);
    for reference in pod.metadata.owner_references.as_deref().unwrap_or(&[]) {
        match reference.kind.as_str() {
            "ReplicaSet" => {
                return match replicasets.get(&(namespace.clone(), reference.name.clone())) {
                    Some(deployment) => workload_id("Deployment", &namespace, deployment),
                    None => workload_id("ReplicaSet", &namespace, &reference.name),
                };
            }
            "StatefulSet" | "DaemonSet" | "Job" => {
                return workload_id(&reference.kind, &namespace, &reference.name)
            }
            _ => {}
        }
    }
    workload_id("Pod", &namespace, &name(&pod.metadata))
}

pub fn replicaset_revision(set: &ReplicaSet) -> Option<i64> {
    set.metadata.annotations.as_ref()?.get("deployment.kubernetes.io/revision")?.parse().ok()
}

/// `(namespace, replica set)` → the Deployment that owns it.
pub fn replicaset_owners(replicasets: &[Arc<ReplicaSet>]) -> HashMap<(String, String), String> {
    replicasets
        .iter()
        .filter_map(|rs| {
            owner(&rs.metadata, "Deployment")
                .map(|deployment| ((ns(&rs.metadata), name(&rs.metadata)), deployment))
        })
        .collect()
}

fn annotation(meta: &ObjectMeta, key: &str) -> Option<String> {
    meta.annotations.as_ref()?.get(key).cloned()
}

/// `(namespace, kind, name)` of a scale target → what scales it.
fn autoscalers(inputs: &Inputs) -> HashMap<(String, String, String), Autoscaler> {
    let mut map = HashMap::new();

    for object in &inputs.scaled_objects {
        let spec = &object.data["spec"];
        let Some(target) = spec["scaleTargetRef"]["name"].as_str() else {
            continue;
        };
        let kind = spec["scaleTargetRef"]["kind"].as_str().unwrap_or("Deployment");
        let namespace = ns(&object.metadata);
        let object_name = name(&object.metadata);
        let hpa_name = object.data["status"]["hpaName"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("keda-hpa-{object_name}"));
        let hpa = inputs
            .hpas
            .iter()
            .find(|h| ns(&h.metadata) == namespace && name(&h.metadata) == hpa_name);
        let paused = annotation(&object.metadata, KEDA_PAUSED_REPLICAS).is_some()
            || annotation(&object.metadata, KEDA_PAUSED).as_deref() == Some("true");
        map.insert(
            (namespace, kind.to_string(), target.to_string()),
            Autoscaler {
                kind: "KEDA".to_string(),
                name: object_name,
                min: spec["minReplicaCount"].as_i64().map(|v| v as i32),
                max: spec["maxReplicaCount"].as_i64().map(|v| v as i32),
                current: hpa.and_then(|h| h.status.as_ref()).and_then(|s| s.current_replicas),
                desired: hpa.and_then(|h| h.status.as_ref()).map(|s| s.desired_replicas),
                paused,
            },
        );
    }

    for hpa in &inputs.hpas {
        if owner(&hpa.metadata, "ScaledObject").is_some() {
            continue;
        }
        let spec = &hpa.spec;
        let key = (
            ns(&hpa.metadata),
            spec.scale_target_ref.kind.clone(),
            spec.scale_target_ref.name.clone(),
        );
        map.entry(key).or_insert_with(|| Autoscaler {
            kind: "HPA".to_string(),
            name: name(&hpa.metadata),
            min: spec.min_replicas,
            max: Some(spec.max_replicas),
            current: hpa.status.as_ref().and_then(|s| s.current_replicas),
            desired: hpa.status.as_ref().map(|s| s.desired_replicas),
            paused: annotation(&hpa.metadata, HPA_PAUSED_MIN).is_some(),
        });
    }

    map
}

fn replica_status(desired: i32, ready: i32, updated: i32, instances: &[Instance]) -> (String, Option<String>) {
    if let Some(failing) = instances.iter().find(|i| FAILING.contains(&i.status.as_str())) {
        return ("degraded".to_string(), Some(format!("{}: {}", failing.name, failing.status)));
    }
    if desired == 0 {
        return ("stopped".to_string(), None);
    }
    if ready >= desired && updated >= desired {
        return ("healthy".to_string(), None);
    }
    ("progressing".to_string(), Some(format!("{ready} of {desired} ready")))
}

type Scalers = HashMap<(String, String, String), Autoscaler>;

/// The pods by workload. What is left at the end belongs to none.
struct Pods(HashMap<String, Vec<Instance>>);

impl Pods {
    fn new(inputs: &Inputs, wanted: &dyn Fn(&str) -> bool) -> Self {
        let owners = replicaset_owners(&inputs.replicasets);
        let mut by_workload: HashMap<String, Vec<Instance>> = HashMap::new();
        for pod in inputs.pods.iter().filter(|p| wanted(&ns(&p.metadata))) {
            by_workload.entry(pod_workload_id(pod, &owners)).or_default().push(instance(pod));
        }
        for instances in by_workload.values_mut() {
            instances.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Self(by_workload)
    }

    fn take(&mut self, id: &str) -> Vec<Instance> {
        self.0.remove(id).unwrap_or_default()
    }
}

/// What every kind of workload has.
fn workload(kind: &str, meta: &ObjectMeta, spec: Option<&PodSpec>, pods: &mut Pods) -> Workload {
    let (namespace, name) = (ns(meta), name(meta));
    let id = workload_id(kind, &namespace, &name);
    let instances = pods.take(&id);
    Workload {
        kind: kind.to_string(),
        images: images(spec),
        restarts: instances.iter().map(|i| i.restarts).sum(),
        created_at: time(&meta.creation_timestamp),
        managed_by: gitops::owner::tool(kind, meta),
        instances,
        id,
        namespace,
        name,
        ..Default::default()
    }
}

struct Replicas {
    desired: i32,
    ready: i32,
    updated: i32,
    available: i32,
}

/// What keeps a number of pods running.
fn replicated(base: Workload, replicas: Replicas) -> Workload {
    let Replicas { desired, ready, updated, available } = replicas;
    let (status, status_detail) = replica_status(desired, ready, updated, &base.instances);
    Workload { desired, ready, updated, available, status, status_detail, restartable: true, ..base }
}

fn scalable(base: Workload, scalers: &Scalers) -> Workload {
    let autoscaler = scalers.get(&(base.namespace.clone(), base.kind.clone(), base.name.clone())).cloned();
    Workload { scalable: true, autoscaler, ..base }
}

fn deployment(d: &Deployment, pods: &mut Pods, scalers: &Scalers) -> Workload {
    let status = d.status.as_ref();
    let replicas = Replicas {
        desired: d.spec.replicas.unwrap_or(1),
        ready: status.and_then(|s| s.ready_replicas).unwrap_or(0),
        updated: status.and_then(|s| s.updated_replicas).unwrap_or(0),
        available: status.and_then(|s| s.available_replicas).unwrap_or(0),
    };
    let base = workload("Deployment", &d.metadata, d.spec.template.spec.as_ref(), pods);
    scalable(replicated(base, replicas), scalers)
}

fn statefulset(s: &StatefulSet, pods: &mut Pods, scalers: &Scalers) -> Workload {
    let status = s.status.as_ref();
    let ready = status.and_then(|s| s.ready_replicas).unwrap_or(0);
    let replicas = Replicas {
        desired: s.spec.replicas.unwrap_or(1),
        ready,
        updated: status.and_then(|s| s.updated_replicas).unwrap_or(ready),
        available: status.and_then(|s| s.available_replicas).unwrap_or(0),
    };
    let base = workload("StatefulSet", &s.metadata, s.spec.template.spec.as_ref(), pods);
    scalable(replicated(base, replicas), scalers)
}

fn daemonset(d: &DaemonSet, pods: &mut Pods) -> Workload {
    let status = d.status.as_ref();
    let ready = status.map(|s| s.number_ready).unwrap_or(0);
    let replicas = Replicas {
        desired: status.map(|s| s.desired_number_scheduled).unwrap_or(0),
        ready,
        updated: status.and_then(|s| s.updated_number_scheduled).unwrap_or(ready),
        available: status.and_then(|s| s.number_available).unwrap_or(0),
    };
    replicated(workload("DaemonSet", &d.metadata, d.spec.template.spec.as_ref(), pods), replicas)
}

fn job_status(job: &Job, succeeded: i32, desired: i32) -> (String, Option<String>) {
    let mut conditions = job.status.iter().flat_map(|s| s.conditions.iter().flatten());
    if let Some(failed) = conditions.find(|c| c.type_ == "Failed" && c.status == "True") {
        return ("failed".to_string(), Some(failed.message.clone().unwrap_or_else(|| "failed".to_string())));
    }
    if succeeded >= desired {
        return ("completed".to_string(), None);
    }
    ("progressing".to_string(), Some(format!("{succeeded} of {desired} done")))
}

fn job(j: &Job, pods: &mut Pods) -> Workload {
    let status = j.status.as_ref();
    let desired = j.spec.as_ref().and_then(|s| s.completions).unwrap_or(1);
    let succeeded = status.and_then(|s| s.succeeded).unwrap_or(0);
    let (state, status_detail) = job_status(j, succeeded, desired);
    Workload {
        desired,
        ready: succeeded,
        updated: succeeded,
        available: status.and_then(|s| s.active).unwrap_or(0),
        status: state,
        status_detail,
        owner: owner(&j.metadata, "CronJob").map(|c| workload_id("CronJob", &ns(&j.metadata), &c)),
        ..workload("Job", &j.metadata, j.spec.as_ref().and_then(|s| s.template.spec.as_ref()), pods)
    }
}

fn cronjob(c: &CronJob, pods: &mut Pods) -> Workload {
    let status = c.status.as_ref();
    let spec = c.spec.job_template.spec.as_ref().and_then(|s| s.template.spec.as_ref());
    Workload {
        available: status.and_then(|s| s.active.as_ref()).map_or(0, |a| a.len() as i32),
        status: if c.spec.suspend.unwrap_or(false) { "suspended" } else { "scheduled" }.to_string(),
        status_detail: status.and_then(|s| time(&s.last_schedule_time)).map(|at| format!("last run {at}")),
        schedule: Some(c.spec.schedule.clone()),
        ..workload("CronJob", &c.metadata, spec, pods)
    }
}

/// Pods that nothing else claimed: bare pods, or pods of a ReplicaSet without a Deployment.
fn unclaimed(id: String, instances: Vec<Instance>) -> Workload {
    let mut parts = id.splitn(3, '/').map(str::to_string);
    let mut part = || parts.next().unwrap_or_default();
    let (kind, namespace, name) = (part(), part(), part());
    let ready = instances.iter().filter(|i| i.ready).count() as i32;
    let desired = instances.len() as i32;
    let (status, status_detail) = match instances.first() {
        Some(first) if kind == "Pod" && first.status == "Completed" => ("completed".to_string(), None),
        _ => replica_status(desired, ready, desired, &instances),
    };
    let first = instances.first();
    Workload {
        desired,
        ready,
        updated: desired,
        available: ready,
        status,
        status_detail,
        images: first.map(|i| i.containers.iter().map(|c| c.image.clone()).collect()).unwrap_or_default(),
        restarts: instances.iter().map(|i| i.restarts).sum(),
        created_at: first.and_then(|i| i.started_at.clone()),
        instances,
        id,
        kind,
        namespace,
        name,
        ..Default::default()
    }
}

fn workloads(inputs: &Inputs, wanted: &dyn Fn(&str) -> bool) -> Vec<Workload> {
    let mut pods = Pods::new(inputs, wanted);
    let scalers = autoscalers(inputs);
    let mut all = Vec::new();
    all.extend(inputs.deployments.iter().filter(|d| wanted(&ns(&d.metadata))).map(|d| deployment(d, &mut pods, &scalers)));
    all.extend(inputs.statefulsets.iter().filter(|s| wanted(&ns(&s.metadata))).map(|s| statefulset(s, &mut pods, &scalers)));
    all.extend(inputs.daemonsets.iter().filter(|d| wanted(&ns(&d.metadata))).map(|d| daemonset(d, &mut pods)));
    all.extend(inputs.jobs.iter().filter(|j| wanted(&ns(&j.metadata))).map(|j| job(j, &mut pods)));
    all.extend(inputs.cronjobs.iter().filter(|c| wanted(&ns(&c.metadata))).map(|c| cronjob(c, &mut pods)));
    all.extend(pods.0.into_iter().map(|(id, instances)| unclaimed(id, instances)));
    all.sort_by(|a, b| (&a.namespace, &a.name, &a.kind).cmp(&(&b.namespace, &b.name, &b.kind)));
    all
}

fn events(inputs: &Inputs, wanted: &dyn Fn(&str) -> bool) -> Vec<EventInfo> {
    let mut events: Vec<EventInfo> = inputs
        .events
        .iter()
        .filter(|e| wanted(&ns(&e.metadata)))
        .map(|e| EventInfo {
            kind: e.type_.clone().unwrap_or_else(|| "Normal".to_string()),
            reason: e.reason.clone().unwrap_or_default(),
            message: e.message.clone().unwrap_or_default(),
            object_kind: e.involved_object.kind.clone().unwrap_or_default(),
            object_name: e.involved_object.name.clone().unwrap_or_default(),
            namespace: ns(&e.metadata),
            count: e.count.unwrap_or(1),
            at: time(&e.last_timestamp)
                .or_else(|| e.event_time.as_ref().map(|t| t.0.to_string()))
                .or_else(|| time(&e.metadata.creation_timestamp)),
        })
        .collect();
    events.sort_by(|a, b| b.at.cmp(&a.at));
    events.truncate(MAX_EVENTS);
    events
}

fn node(n: &Node, pods: &[Arc<Pod>]) -> NodeInfo {
    let node_name = name(&n.metadata);
    let on_it = pods.iter().filter(|p| p.spec.as_ref().and_then(|s| s.node_name.as_ref()) == Some(&node_name)).count() as i32;
    let status = n.status.as_ref();
    let capacity = status.and_then(|s| s.capacity.as_ref());
    let roles = n
        .metadata
        .labels
        .as_ref()
        .map(|labels| {
            labels
                .keys()
                .filter_map(|k| k.strip_prefix("node-role.kubernetes.io/"))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    NodeInfo {
        ready: status
            .and_then(|s| s.conditions.as_ref())
            .is_some_and(|c| c.iter().any(|c| c.type_ == "Ready" && c.status == "True")),
        pressure: status
            .and_then(|s| s.conditions.as_ref())
            .into_iter()
            .flatten()
            .filter(|c| c.status == "True")
            .filter_map(|c| match c.type_.as_str() {
                "MemoryPressure" => Some("memory"),
                "DiskPressure" => Some("disk"),
                "PIDPressure" => Some("processes"),
                _ => None,
            })
            .map(str::to_string)
            .collect(),
        schedulable: !n.spec.as_ref().and_then(|s| s.unschedulable).unwrap_or(false),
        roles,
        version: status
            .and_then(|s| s.node_info.as_ref())
            .map(|i| i.kubelet_version.clone())
            .unwrap_or_default(),
        cpu_capacity_m: capacity
            .and_then(|c| c.get("cpu"))
            .and_then(|q| quantity::cpu_millis(&q.0)),
        mem_capacity: capacity
            .and_then(|c| c.get("memory"))
            .and_then(|q| quantity::bytes(&q.0)),
        cpu_requested_m: requested(pods, &node_name, "cpu", quantity::cpu_millis),
        mem_requested: requested(pods, &node_name, "memory", quantity::bytes),
        taints: n
            .spec
            .iter()
            .flat_map(|s| s.taints.iter().flatten())
            .map(|t| match &t.value {
                Some(value) => format!("{}={value}: {}", t.key, t.effect),
                None => format!("{}: {}", t.key, t.effect),
            })
            .collect(),
        system: status.and_then(|s| s.node_info.as_ref()).map(|i| format!("{}, kernel {}", i.os_image, i.kernel_version)).unwrap_or_default(),
        pods: on_it,
        created_at: time(&n.metadata.creation_timestamp),
        name: node_name,
    }
}

pub fn build(inputs: &Inputs, namespaces: Option<&[String]>, errors: Vec<String>) -> Snapshot {
    let wanted = |namespace: &str| namespaces.is_none_or(|list| list.iter().any(|n| n == namespace));
    let workloads = workloads(inputs, &wanted);
    let mut nodes: Vec<NodeInfo> = inputs.nodes.iter().map(|n| node(n, &inputs.pods)).collect();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    let namespaces: BTreeSet<String> = workloads.iter().map(|w| w.namespace.clone()).collect();
    Snapshot {
        at: chrono::Utc::now().to_rfc3339(),
        workloads,
        events: events(inputs, &wanted),
        nodes,
        namespaces: namespaces.into_iter().collect(),
        errors,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/snapshot.rs"]
mod tests;
