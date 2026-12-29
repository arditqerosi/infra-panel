//! The copies in a cluster, read from their namespaces.

use super::objects::{password_in, STEPS_MEMORY};
use super::setup::middlewares;
use super::{name, BRANCH, BY, DONE, GRANT, HOST, NAME, OF, PREVIEW, PROBLEM, STEPS, STEPS_LABEL, UNTIL, VERSION};
use crate::cluster::model::Cluster;
use crate::k8s::quantity;
use crate::k8s::rights::within;
use chrono::{DateTime, Utc};
use k8s_openapi::api::core::v1::{ContainerStatus, Namespace, Pod, ResourceQuota};
use kube::api::{ListParams, LogParams};
use kube::{Api, Client};
use serde::Serialize;
use std::collections::BTreeSet;

const LOG_BYTES: i64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Preview {
    pub name: String,
    pub namespace: String,
    /// The project it is a copy of.
    pub project: String,
    pub branch: String,
    pub version: String,
    pub host: String,
    pub by: String,
    pub created: String,
    /// `None` when somebody took it away: such a copy is never removed by itself.
    pub until: Option<String>,
    /// `starting`, `running` (its steps), `ready`, `failed` or `removing`
    pub state: String,
    pub problem: Option<String>,
    /// Bytes that it may use.
    pub memory: i64,
    /// It is written on the namespace that its steps succeeded.
    #[serde(skip)]
    pub remembered: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepState {
    pub step_id: String,
    pub name: String,
    /// `pending`, `running`, `success`, `failed` or `skipped`
    pub status: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

/// The project of a row: its first namespace, which is the same in everybody's app.
pub fn project_of(cluster: &Cluster) -> String {
    let first = cluster.namespace_list().and_then(|list| list.into_iter().next());
    name::of_project(&first.unwrap_or_else(|| cluster.name.clone()))
}

fn annotation(namespace: &Namespace, key: &str) -> Option<String> {
    namespace.metadata.annotations.as_ref()?.get(key).cloned().filter(|value| !value.is_empty())
}

pub fn is_copy(namespace: &Namespace) -> bool {
    namespace.metadata.labels.as_ref().and_then(|l| l.get(PREVIEW)).map(String::as_str) == Some("true")
}

fn waiting_reason(status: &ContainerStatus) -> Option<String> {
    let waiting = status.state.as_ref()?.waiting.as_ref()?;
    let reason = waiting.reason.as_deref().filter(|r| !matches!(*r, "PodInitializing" | "ContainerCreating"))?;
    Some(format!("{reason}: {}", waiting.message.as_deref().unwrap_or_default()).trim_end_matches([':', ' ']).to_string())
}

/// The containers of the pod with the steps, as steps.
pub fn steps(pod: &Pod) -> Vec<StepState> {
    let Some(spec) = &pod.spec else { return Vec::new() };
    let names: Vec<String> = pod.metadata.annotations.as_ref().and_then(|a| a.get("infra-panel/steps")).and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
    let status = pod.status.as_ref();
    let states: Vec<&ContainerStatus> = status.iter().flat_map(|s| s.init_container_statuses.iter().flatten().chain(s.container_statuses.iter().flatten())).collect();
    let ended = matches!(status.and_then(|s| s.phase.as_deref()), Some("Failed" | "Succeeded"));
    let mut failed = false;
    let containers = spec.init_containers.iter().flatten().chain(&spec.containers);
    containers
        .enumerate()
        .map(|(index, container)| {
            let state = states.iter().find(|s| s.name == container.name).and_then(|s| s.state.as_ref());
            let time = |t: &k8s_openapi::apimachinery::pkg::apis::meta::v1::Time| t.0.to_string();
            let done = state.and_then(|s| s.terminated.as_ref());
            let runs = state.and_then(|s| s.running.as_ref());
            let status = match (done, runs) {
                _ if failed => "skipped",
                (Some(done), _) if done.exit_code == 0 => "success",
                (Some(_), _) => "failed",
                (None, Some(_)) if !ended => "running",
                (None, _) if ended => "skipped",
                _ => "pending",
            };
            failed |= status == "failed";
            StepState {
                step_id: container.name.clone(),
                name: if index == 0 { "Network and files".to_string() } else { names.get(index - 1).cloned().unwrap_or_else(|| container.name.clone()) },
                status: status.to_string(),
                started_at: done.and_then(|d| d.started_at.as_ref()).or(runs.and_then(|r| r.started_at.as_ref())).map(time),
                finished_at: done.and_then(|d| d.finished_at.as_ref()).map(time),
            }
        })
        .collect()
}

fn succeeded(namespace: &Namespace) -> bool {
    annotation(namespace, DONE).is_some_and(|done| Some(done) == annotation(namespace, VERSION))
}

fn state(namespace: &Namespace, pod: Option<&Pod>) -> (&'static str, Option<String>) {
    let status = namespace.status.as_ref();
    if namespace.metadata.deletion_timestamp.is_some() {
        return ("removing", status.and_then(|s| hanging(s.conditions.as_deref().unwrap_or_default())));
    }
    let problem = annotation(namespace, PROBLEM);
    let done = succeeded(namespace);
    let Some(pod) = pod.filter(|p| p.metadata.deletion_timestamp.is_none()) else {
        return match problem {
            Some(problem) => ("failed", Some(problem)),
            None if done => ("ready", None),
            None => ("starting", None),
        };
    };
    let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref()).unwrap_or("Pending");
    let steps = steps(pod);
    match phase {
        "Succeeded" => ("ready", None),
        "Failed" => {
            let step = steps.iter().find(|s| s.status == "failed").map(|s| format!("The step {} failed", s.name));
            let late = pod.status.as_ref().and_then(|s| s.reason.as_deref()) == Some("DeadlineExceeded");
            let why = if late { Some("The steps took longer than an hour, so they were stopped".to_string()) } else { problem.or(step) };
            ("failed", why.or_else(|| pod.status.as_ref().and_then(|s| s.message.clone())))
        }
        _ if problem.is_some() => ("failed", problem),
        _ => {
            let all = pod.status.iter().flat_map(|s| s.init_container_statuses.iter().flatten().chain(s.container_statuses.iter().flatten()));
            let waits = all.filter_map(waiting_reason).next();
            let unplaced = pod.status.iter().flat_map(|s| s.conditions.iter().flatten()).find(|c| c.type_ == "PodScheduled" && c.status == "False").and_then(|c| c.message.clone());
            ("running", waits.or(unplaced))
        }
    }
}

/// What keeps a namespace from going, in the words of Kubernetes.
pub fn hanging(conditions: &[k8s_openapi::api::core::v1::NamespaceCondition]) -> Option<String> {
    let blocks = |c: &&k8s_openapi::api::core::v1::NamespaceCondition| c.status == "True";
    let told: Vec<String> = conditions.iter().filter(blocks).filter_map(|c| c.message.clone()).collect();
    (!told.is_empty()).then(|| told.join(" "))
}

pub fn of(namespace: &Namespace, pod: Option<&Pod>, quota: Option<&ResourceQuota>) -> Option<Preview> {
    if !is_copy(namespace) {
        return None;
    }
    let (state, problem) = state(namespace, pod);
    let text = |key: &str| annotation(namespace, key).unwrap_or_default();
    let memory = quota.and_then(|q| q.spec.as_ref()?.hard.as_ref()?.get("limits.memory")).and_then(|q| quantity::bytes(&q.0));
    Some(Preview {
        name: text(NAME),
        namespace: namespace.metadata.name.clone()?,
        project: namespace.metadata.labels.as_ref().and_then(|l| l.get(OF)).cloned().unwrap_or_default(),
        branch: text(BRANCH),
        version: text(VERSION),
        host: text(HOST),
        by: text(BY),
        created: namespace.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()).unwrap_or_default(),
        until: annotation(namespace, UNTIL),
        state: state.to_string(),
        problem,
        memory: memory.map_or(0, |all| (all - STEPS_MEMORY * 1024 * 1024).max(0)),
        remembered: succeeded(namespace),
    })
}

/// Of every project in the cluster.
pub async fn all(client: &Client) -> Result<Vec<Preview>, String> {
    let (namespaces, pods, quotas) = (Api::<Namespace>::all(client.clone()), Api::<Pod>::all(client.clone()), Api::<ResourceQuota>::all(client.clone()));
    let (copies, steps) = (ListParams::default().labels(&format!("{PREVIEW}=true")), ListParams::default().labels(STEPS_LABEL));
    let named = ListParams::default().fields("metadata.name=preview");
    let (namespaces, pods, quotas) = tokio::try_join!(
        within("list namespaces", GRANT, namespaces.list(&copies)),
        within("list pods", GRANT, pods.list(&steps)),
        within("list resource quotas", GRANT, quotas.list(&named)),
    )?;
    let mut list: Vec<Preview> = namespaces
        .items
        .iter()
        .filter_map(|namespace| {
            let own = namespace.metadata.name.as_ref();
            let pod = pods.items.iter().find(|p| p.metadata.namespace.as_ref() == own && p.metadata.name.as_deref() == Some(STEPS));
            of(namespace, pod, quotas.items.iter().find(|q| q.metadata.namespace.as_ref() == own))
        })
        .collect();
    list.sort_by(|a, b| b.created.cmp(&a.created));
    Ok(list)
}

/// A project sees its own copies, a cluster those of all its projects.
pub fn belongs(cluster: &Cluster, copy: &Preview) -> bool {
    cluster.part_of.is_none() || copy.project == project_of(cluster)
}

/// The namespace of a copy that this row may change.
pub async fn find(client: &Client, cluster: &Cluster, namespace: &str) -> Result<(Namespace, Preview, Option<Pod>), String> {
    let there = within("read the namespace", GRANT, Api::<Namespace>::all(client.clone()).get_opt(namespace)).await?.ok_or("This copy is gone")?;
    let pod = within("read the steps", GRANT, Api::<Pod>::namespaced(client.clone(), namespace).get_opt(STEPS)).await?;
    let quota = within("read the limits", GRANT, Api::<ResourceQuota>::namespaced(client.clone(), namespace).get_opt("preview")).await?;
    let copy = of(&there, pod.as_ref(), quota.as_ref()).ok_or_else(|| format!("{namespace} is not a preview environment that this app made"))?;
    if !belongs(cluster, &copy) {
        return Err(format!("{} is a copy of another project", copy.name));
    }
    Ok((there, copy, pod))
}

pub async fn log(client: &Client, namespace: &str, step: &str) -> Result<String, String> {
    let params = LogParams { container: Some(step.to_string()), limit_bytes: Some(LOG_BYTES), tail_lines: Some(2000), ..Default::default() };
    within("read the log of a step", GRANT, Api::<Pod>::namespaced(client.clone(), namespace).logs(STEPS, &params)).await
}

pub async fn password(client: &Client, namespace: &str) -> Result<Option<String>, String> {
    let rule = within("read the password of the copy", GRANT, middlewares(client).get_opt(namespace)).await?;
    Ok(rule.and_then(|rule| password_in(&rule.data)))
}

/// `None` = it has no date that can be read, so nothing is done.
pub fn ended(copy: &Preview, now: DateTime<Utc>) -> Option<bool> {
    let until = DateTime::parse_from_rfc3339(copy.until.as_deref()?).ok()?;
    Some(until <= now)
}

/// The names of all copies, for what looks after real programs only: alarms and backups.
pub(crate) async fn namespaces(client: &Client) -> Result<BTreeSet<String>, String> {
    let params = ListParams::default().labels(&format!("{PREVIEW}=true"));
    let found = within("list namespaces", GRANT, Api::<Namespace>::all(client.clone()).list(&params)).await?;
    Ok(found.items.into_iter().filter_map(|n| n.metadata.name).collect())
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/previews/copies.rs"]
mod tests;
