//! Finds the databases and file stores in the running pods, and names what is not covered.

use super::exec::ask;
use super::files;
use crate::backup::engines::{self, Kind};
use crate::backup::service::{self, checked, Database, Found};
use crate::error::map_err;
use crate::k8s::snapshot::pod_status;
use futures::StreamExt;
use k8s_openapi::api::core::v1::{Container, Pod};
use kube::api::ListParams;
use kube::{Api, Client};
use std::collections::{BTreeMap, BTreeSet};

/// Names in an image that is worth a look even without a volume.
const IMAGES: [&str; 14] = ["postgres", "postgis", "timescale", "pgvector", "spilo", "mysql", "mariadb", "percona", "mongo", "redis", "valkey", "mssql", "oracle", "database/free"];
const SYSTEM: [&str; 3] = ["kube-system", "kube-public", "kube-node-lease"];

#[derive(Debug, Clone)]
pub struct Target {
    /// `service` is `namespace.workload`, `container` the container in the pod.
    pub database: Database,
    pub(super) namespace: String,
    pub(super) pod: String,
    /// Redis: what its start command gives as the password.
    pub(super) password: String,
    /// `namespace/name` of the volume claims that its container mounts.
    pub(super) claims: Vec<String>,
}

impl Target {
    pub fn pod(&self) -> &str {
        &self.pod
    }
}

#[derive(Debug, Default)]
pub struct Look {
    pub targets: Vec<Target>,
    pub not_covered: Vec<String>,
    /// Databases that this app supports, and that did not answer.
    pub failed: Vec<String>,
}

/// `--requirepass x` in the start command, also when it is one line for a shell.
fn password_of(container: &Container) -> String {
    let words = container.command.iter().chain(&container.args).flatten();
    let words: Vec<&str> = words.flat_map(|w| w.split_whitespace()).map(|w| w.trim_matches(['"', '\''])).collect();
    let at = words.iter().position(|w| *w == "--requirepass");
    at.and_then(|at| words.get(at + 1)).unwrap_or(&"").to_string()
}

/// The Deployment, StatefulSet or whatever made the pod.
pub(crate) fn workload(pod: &Pod) -> String {
    let name = pod.metadata.name.clone().unwrap_or_default();
    let Some(owner) = pod.metadata.owner_references.as_ref().and_then(|owners| owners.first()) else { return name };
    let hash = pod.metadata.labels.as_ref().and_then(|labels| labels.get("pod-template-hash"));
    match hash.and_then(|hash| owner.name.strip_suffix(&format!("-{hash}"))) {
        Some(deployment) if owner.kind == "ReplicaSet" => deployment.to_string(),
        _ => owner.name.clone(),
    }
}

fn keeps_data(pod: &Pod, container: &Container) -> bool {
    let volumes = pod.spec.as_ref().and_then(|s| s.volumes.as_deref()).unwrap_or_default();
    let lasting = |name: &str| volumes.iter().any(|v| v.name == name && (v.persistent_volume_claim.is_some() || v.host_path.is_some()));
    container.volume_mounts.iter().flatten().any(|mount| lasting(&mount.name))
}

/// A container of a workload: `namespace.workload` and its name.
type Source = (String, String);

/// The volume claims that a container mounts.
fn claims<'a>(pod: &'a Pod, container: &'a Container) -> impl Iterator<Item = &'a str> {
    let volumes = pod.spec.as_ref().and_then(|s| s.volumes.as_deref()).unwrap_or_default();
    container.volume_mounts.iter().flatten().filter_map(|mount| {
        let volume = volumes.iter().find(|v| v.name == mount.name)?;
        Some(volume.persistent_volume_claim.as_ref()?.claim_name.as_str())
    })
}

/// The claims of which no container is `told`: neither backed up nor named as a problem. Without
/// this, files and data of an unknown kind would be left out in silence. `mounts` is by namespace
/// and claim, since a container next to a database can mount the same one.
fn left_out(mounts: &BTreeMap<(String, String), BTreeSet<Source>>, told: &BTreeSet<Source>) -> Vec<String> {
    let silent = mounts.iter().filter(|(_, sources)| sources.is_disjoint(told));
    silent
        .filter_map(|((_, claim), sources)| Some(format!("{}: volume {claim} has no database or file store that this app knows", sources.first()?.0)))
        .collect()
}

/// Workloads with a volume of which no pod is ready. They cannot be read now, and without this a
/// database that is down would be missing from a backup that says it worked.
fn not_ready(pods: &[Pod]) -> Vec<String> {
    let service = |pod: &Pod| format!("{}.{}", pod.metadata.namespace.clone().unwrap_or_default(), workload(pod));
    let ready: BTreeSet<String> = pods.iter().filter(|pod| pod_status(pod).1).map(service).collect();
    let over = |pod: &Pod| pod.status.as_ref().and_then(|s| s.phase.as_deref()).is_some_and(|phase| matches!(phase, "Succeeded" | "Failed"));
    let system = |pod: &Pod| pod.metadata.namespace.as_deref().is_some_and(|name| SYSTEM.contains(&name));
    let keeps = |pod: &Pod| pod.spec.iter().flat_map(|spec| &spec.containers).any(|container| claims(pod, container).next().is_some());
    let waiting = pods.iter().filter(|pod| !over(pod) && !system(pod) && keeps(pod)).map(service);
    waiting.filter(|name| !ready.contains(name)).map(|name| format!("{name}: it is not ready, so this app could not look into it")).collect()
}

/// Which of the variables that tell the engine are set in the container. Never their values.
fn marks_script() -> String {
    let names: Vec<&str> = engines::ALL.iter().flat_map(|kind| kind.engine().marks()).copied().collect();
    format!("for v in {1}; do eval \"[ -n \\\"\\${{$v+x}}\\\" ]\" && echo $v; done; command -v {0} >/dev/null && echo {0}; true", files::PROGRAM, names.join(" "))
}

/// Each bucket is one target. A part of the store that has no filer is named by its volume.
async fn look_into_files(client: &Client, first: &Target) -> Look {
    let service = &first.database.service;
    let (buckets, not_covered) = match files::look(client, first).await {
        Ok(found) => found.unwrap_or_default(),
        Err(e) => return Look { failed: vec![format!("{service}: {e}")], ..Look::default() },
    };
    let target = |name: String| Target { database: Database { name, kind: Kind::Seaweedfs, ..first.database.clone() }, ..first.clone() };
    Look { targets: buckets.into_iter().map(target).collect(), not_covered, ..Look::default() }
}

/// The copies of one container of a workload. One of them is enough, best the one that can be
/// written to.
async fn look_into(client: &Client, copies: Vec<(Target, String)>) -> Look {
    let mut look = Look::default();
    let Some((first, image)) = copies.first() else { return look };
    let service = first.database.service.clone();
    let named = IMAGES.iter().any(|part| image.contains(part));
    let marks = match ask(client, first, &marks_script()).await {
        Ok(marks) => marks,
        Err(e) => {
            // Not every container has a shell.
            if named {
                look.failed.push(format!("{service}: {e}"));
            }
            return look;
        }
    };
    if marks.split_whitespace().any(|mark| mark == files::PROGRAM) {
        return look_into_files(client, first).await;
    }
    let known = engines::of_variables(marks.split_whitespace());
    let kind = known.unwrap_or(Kind::Sqlite);
    let mut error = None;
    for (mut target, _) in copies {
        target.database.kind = kind;
        let mut found = Found::default();
        match ask(client, &target, &kind.engine().list()).await.and_then(|names| found.add(&target.database, &names)) {
            Ok(primary) => {
                error = None;
                look.not_covered = found.not_covered;
                look.targets = found.databases.into_iter().map(|database| Target { database, ..target.clone() }).collect();
                if primary {
                    break;
                }
            }
            Err(e) => error = Some(e),
        }
    }
    match error {
        Some(e) if known.is_some() && look.targets.is_empty() => look.failed.push(format!("{service}: {e}")),
        _ if known.is_none() && named && look.targets.is_empty() => {
            look.not_covered.push(format!("{service}: the image is not built like the official one, so this app does not know how to sign in"));
        }
        _ => {}
    }
    look
}

/// The databases in the running pods.
pub async fn find(client: &Client, namespaces: Option<&[String]>) -> Result<Look, String> {
    let mut pods = Vec::new();
    match namespaces {
        None => {
            pods = Api::<Pod>::all(client.clone()).list(&ListParams::default()).await.map_err(map_err)?.items;
            // Test data of a temporary copy is not worth a backup.
            let copies = crate::cluster::previews::copies::namespaces(client).await?;
            pods.retain(|pod| !pod.metadata.namespace.as_ref().is_some_and(|namespace| copies.contains(namespace)));
        }
        Some(names) => {
            for name in names {
                pods.extend(Api::<Pod>::namespaced(client.clone(), name).list(&ListParams::default()).await.map_err(map_err)?.items);
            }
        }
    }
    let mut look = Look::default();
    let mut groups: BTreeMap<Source, Vec<(Target, String)>> = BTreeMap::new();
    let mut mounts: BTreeMap<(String, String), BTreeSet<Source>> = BTreeMap::new();
    let mut told: BTreeSet<Source> = BTreeSet::new();
    for pod in pods.iter().filter(|pod| pod_status(pod).1) {
        let namespace = pod.metadata.namespace.clone().unwrap_or_default();
        if SYSTEM.contains(&namespace.as_str()) {
            continue;
        }
        for container in pod.spec.iter().flat_map(|spec| &spec.containers) {
            let image = container.image.clone().unwrap_or_default();
            let service = format!("{namespace}.{}", workload(pod));
            let source = (service.clone(), container.name.clone());
            for claim in claims(pod, container) {
                mounts.entry((namespace.clone(), claim.to_string())).or_default().insert(source.clone());
            }
            if let Some(name) = service::not_supported(&image) {
                told.insert(source);
                look.not_covered.push(format!("{service}: {name} is not supported"));
                continue;
            }
            if !keeps_data(pod, container) && !IMAGES.iter().any(|part| image.contains(part)) {
                continue;
            }
            let target = Target {
                database: Database { service: service.clone(), name: String::new(), kind: Kind::Sqlite, container: container.name.clone() },
                namespace: namespace.clone(),
                pod: pod.metadata.name.clone().unwrap_or_default(),
                password: password_of(container),
                claims: claims(pod, container).map(|claim| format!("{namespace}/{claim}")).collect(),
            };
            groups.entry(source).or_default().push((target, image));
        }
    }
    let looks: Vec<(Source, Look)> = futures::stream::iter(groups.into_iter().map(|(source, mut copies)| async move {
        copies.sort_by(|a, b| a.0.pod.cmp(&b.0.pod));
        (source, look_into(client, copies).await)
    }))
    .buffered(8)
    .collect()
    .await;
    for (source, one) in looks {
        if !(one.targets.is_empty() && one.not_covered.is_empty() && one.failed.is_empty()) {
            told.insert(source);
        }
        look.not_covered.extend(one.not_covered);
        look.failed.extend(one.failed);
        for mut target in one.targets {
            // Two containers of one pod with a database of the same name.
            if look.targets.iter().any(|t| t.database.service == target.database.service && t.database.name == target.database.name) {
                target.database.service = format!("{}.{}", target.database.service, target.database.container);
            }
            checked("workload", &target.database.service)?;
            look.targets.push(target);
        }
    }
    look.not_covered.extend(left_out(&mounts, &told));
    look.not_covered.extend(not_ready(&pods));
    look.not_covered.sort();
    look.not_covered.dedup();
    Ok(look)
}

#[cfg(test)]
#[path = "../../../tests/unit/backup/cluster/find.rs"]
mod tests;
