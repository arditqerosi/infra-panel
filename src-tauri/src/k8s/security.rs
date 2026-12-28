//! How safe a cluster is set up. The check only reads, and says so when it may not read something.

use crate::k8s::config;
use crate::k8s::snapshot::{pod_workload_id, replicaset_owners, Inputs};
use crate::runtime::model::split_id;
use crate::server::security::{Finding, Level, PRIVATE_PORTS};
use chrono::NaiveDate;
use k8s_openapi::api::authorization::v1::{ResourceAttributes, SelfSubjectAccessReview, SelfSubjectAccessReviewSpec};
use k8s_openapi::api::core::v1::{Container, Pod, PodSpec, Service};
use k8s_openapi::api::rbac::v1::{ClusterRole, ClusterRoleBinding, PolicyRule, Role, RoleBinding, RoleRef, Subject};
use kube::api::{ListParams, PostParams};
use kube::{Api, Client};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

const ANSWER_WITHIN: Duration = Duration::from_secs(20);

/// The last day with fixes of each version, from https://endoflife.date/kubernetes.
const FIXES_UNTIL: &[(u32, &str)] = &[
    (32, "2026-02-28"),
    (33, "2026-06-28"),
    (34, "2026-10-27"),
    (35, "2027-02-28"),
    (36, "2027-06-28"),
    (37, "2027-10-28"),
    (38, "2028-02-28"),
];
const SOON_DAYS: i64 = 60;

/// The cluster's own parts need more rights than an application.
const SYSTEM_NAMESPACES: &[&str] = &["kube-system", "kube-public", "kube-node-lease"];
/// Whoever writes here owns the node.
const NODE_PATHS: &[&str] = &["/", "/etc", "/root", "/var/run", "/run", "/var/lib/kubelet", "/var/lib/rancher"];
const STRONG_CAPABILITIES: &[&str] = &["ALL", "SYS_ADMIN", "SYS_MODULE", "SYS_PTRACE"];

fn system(namespace: &str) -> bool {
    SYSTEM_NAMESPACES.contains(&namespace)
}

/// `bad` when there is something to list, else `Fine`.
fn listed(bad: Level, title: &str, detail: &str, fine: &str, items: BTreeSet<String>) -> Finding {
    let (level, detail) = if items.is_empty() { (Level::Fine, fine) } else { (bad, detail) };
    Finding { level, title: title.to_string(), detail: detail.to_string(), items: items.into_iter().collect() }
}

fn unknown(title: &str, detail: String) -> Finding {
    Finding { level: Level::Unknown, title: title.to_string(), detail, items: Vec::new() }
}

fn may_be_root(pod: &PodSpec, container: &Container) -> Option<&'static str> {
    let own = container.security_context.as_ref();
    let shared = pod.security_context.as_ref();
    let user = own.and_then(|s| s.run_as_user).or(shared.and_then(|s| s.run_as_user));
    let not_root = own.and_then(|s| s.run_as_non_root).or(shared.and_then(|s| s.run_as_non_root));
    match (user, not_root) {
        (Some(0), _) => Some("set to root"),
        (Some(_), _) | (None, Some(true)) => None,
        (None, _) => Some("the image decides"),
    }
}

fn owns_node(container: &Container) -> bool {
    let Some(context) = &container.security_context else { return false };
    let added = context.capabilities.iter().flat_map(|c| c.add.iter().flatten());
    context.privileged == Some(true)
        || added.map(|c| c.trim_start_matches("CAP_")).any(|c| STRONG_CAPABILITIES.contains(&c))
}

fn unpinned(image: &str) -> bool {
    if image.contains('@') {
        return false;
    }
    // A colon before the last slash is a port.
    let name = image.rsplit('/').next().unwrap_or(image);
    name.split_once(':').is_none_or(|(_, tag)| tag == "latest")
}

fn is_running(pod: &Pod) -> bool {
    !matches!(pod.status.as_ref().and_then(|s| s.phase.as_deref()), Some("Succeeded" | "Failed"))
}

/// An application, by one of its pods: those of one workload are alike.
struct Running<'a> {
    kind: String,
    /// With its namespace.
    name: String,
    spec: &'a PodSpec,
}

impl Running<'_> {
    fn all_containers(&self) -> impl Iterator<Item = &Container> {
        self.spec.containers.iter().chain(self.spec.init_containers.iter().flatten())
    }

    /// Folders of the node that it mounts.
    fn node_paths(&self) -> impl Iterator<Item = &str> {
        self.spec.volumes.iter().flatten().filter_map(|v| v.host_path.as_ref()).map(|h| h.path.as_str())
    }
}

fn running<'a>(inputs: &'a Inputs, wanted: &dyn Fn(&str) -> bool) -> Vec<Running<'a>> {
    let owners = replicaset_owners(&inputs.replicasets);
    let mut specs: BTreeMap<String, &PodSpec> = BTreeMap::new();
    for pod in inputs.pods.iter().filter(|p| is_running(p)) {
        let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
        if let (true, false, Some(spec)) = (wanted(namespace), system(namespace), &pod.spec) {
            specs.insert(pod_workload_id(pod, &owners), spec);
        }
    }
    let named = specs.iter().filter_map(|(id, spec)| Some((split_id(id).ok()?, *spec)));
    named.map(|((kind, namespace, name), spec)| Running { kind: kind.to_string(), name: format!("{namespace}/{name}"), spec }).collect()
}

fn full_power(app: &Running) -> Vec<String> {
    app.all_containers().filter(|c| owns_node(c)).map(|c| format!("{}: {}", app.name, c.name)).collect()
}

fn owns_node_path(path: &str) -> bool {
    let trimmed = if path == "/" { path } else { path.trim_end_matches('/') };
    NODE_PATHS.contains(&trimmed) || trimmed.ends_with(".sock")
}

fn shares_node(app: &Running) -> Vec<String> {
    let shares: Vec<&str> = [(app.spec.host_network, "network"), (app.spec.host_pid, "processes"), (app.spec.host_ipc, "shared memory")]
        .into_iter()
        .filter_map(|(on, what)| (on == Some(true)).then_some(what))
        .collect();
    if shares.is_empty() { Vec::new() } else { vec![format!("{}: {}", app.name, shares.join(", "))] }
}

fn may_run_as_root(app: &Running) -> Vec<String> {
    app.all_containers().filter_map(|c| Some(format!("{}: {} ({})", app.name, c.name, may_be_root(app.spec, c)?))).collect()
}

fn no_memory_limit(app: &Running) -> Vec<String> {
    let limited = |c: &Container| c.resources.as_ref().and_then(|r| r.limits.as_ref()).is_some_and(|l| l.contains_key("memory"));
    app.spec.containers.iter().filter(|c| !limited(c)).map(|c| format!("{}: {}", app.name, c.name)).collect()
}

fn no_readiness_check(app: &Running) -> Vec<String> {
    let lacks = matches!(app.kind.as_str(), "Deployment" | "StatefulSet") && app.spec.containers.iter().all(|c| c.readiness_probe.is_none());
    if lacks { vec![app.name.clone()] } else { Vec::new() }
}

fn no_fixed_version(app: &Running) -> Vec<String> {
    app.all_containers().filter_map(|c| c.image.as_deref()).filter(|image| unpinned(image)).map(|image| format!("{}: {image}", app.name)).collect()
}

fn workloads(inputs: &Inputs, wanted: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let apps = running(inputs, wanted);
    let every = |check: fn(&Running) -> Vec<String>| -> BTreeSet<String> { apps.iter().flat_map(check).collect() };
    let own_node_paths = apps.iter().flat_map(Running::node_paths).any(owns_node_path);
    vec![
        listed(
            Level::Bad,
            "Containers with full power over their node",
            "Privileged, or with a right that comes to the same. Whoever breaks into one has the node and everything on it.",
            "No application runs privileged.",
            every(full_power),
        ),
        listed(
            if own_node_paths { Level::Bad } else { Level::Warning },
            "Folders of the node inside containers",
            "A hostPath volume reaches out of the container. A socket or a system folder is as good as the whole node.",
            "No application mounts a folder of the node.",
            every(|w| w.node_paths().map(|path| format!("{}: {path}", w.name)).collect()),
        ),
        listed(
            Level::Warning,
            "Containers that share the node's network or processes",
            "They pass by the network policies and see what others on the node do.",
            "Every application keeps to its own network and processes.",
            every(shares_node),
        ),
        listed(
            Level::Warning,
            "Containers that run as root, or may",
            "Set runAsNonRoot: true, or a runAsUser above 0. Without either the image decides.",
            "No application runs as root.",
            every(may_run_as_root),
        ),
        listed(
            Level::Warning,
            "Containers without a memory limit",
            "One leak can take the memory of the whole node, and others are stopped for it.",
            "Every container has a memory limit.",
            every(no_memory_limit),
        ),
        listed(
            Level::Warning,
            "Workloads without a readiness check",
            "A new version gets visitors before it can answer, and a broken one counts as rolled out.",
            "Every workload says when it is ready.",
            every(no_readiness_check),
        ),
        listed(
            Level::Warning,
            "Images without a fixed version",
            "latest or no tag: a restart can bring another version, and a rollback brings back the same one.",
            "Every image names its version.",
            every(no_fixed_version),
        ),
    ]
}

fn unprotected(inputs: &Inputs, protected: &BTreeSet<String>, wanted: &dyn Fn(&str) -> bool) -> Finding {
    let open = inputs
        .pods
        .iter()
        .filter(|p| is_running(p))
        .filter_map(|p| p.metadata.namespace.clone())
        .filter(|n| wanted(n) && !system(n) && !protected.contains(n))
        .collect();
    listed(
        Level::Warning,
        "Namespaces without a network policy",
        "Every pod of the cluster can call every pod here, a database too.",
        "Every namespace with applications has a network policy.",
        open,
    )
}

fn open_services(services: &[Service], wanted: &dyn Fn(&str) -> bool) -> Finding {
    let mut private = false;
    let mut items = BTreeSet::new();
    for service in services {
        let namespace = service.metadata.namespace.as_deref().unwrap_or_default();
        let Some(spec) = service.spec.as_ref().filter(|_| wanted(namespace) && !system(namespace)) else { continue };
        let kind = spec.type_.as_deref().unwrap_or_default();
        if !matches!(kind, "LoadBalancer" | "NodePort") {
            continue;
        }
        for port in spec.ports.iter().flatten() {
            // What a website needs, through a load balancer made for it.
            if kind == "LoadBalancer" && matches!(port.port, 80 | 443) {
                continue;
            }
            let known = PRIVATE_PORTS.iter().find(|(number, _)| i32::from(*number) == port.port).map(|(_, name)| *name);
            private |= known.is_some();
            let number = if kind == "NodePort" { port.node_port.unwrap_or(port.port) } else { port.port };
            let what = known.map(|k| format!(", {k}")).unwrap_or_default();
            items.insert(format!("{namespace}/{}: {kind}, port {number}{what}", service.metadata.name.as_deref().unwrap_or_default()));
        }
    }
    listed(
        if private { Level::Bad } else { Level::Warning },
        "Services open to the outside",
        "Reachable without an ingress, unless a firewall is in front. A tunnel of this app needs none of it.",
        "Nothing but web ports is open to the outside.",
        items,
    )
}

fn version(minor: Option<u32>, name: &str, today: NaiveDate) -> Finding {
    const TITLE: &str = "Kubernetes version";
    let single = |level, detail| Finding { level, title: TITLE.to_string(), detail, items: Vec::new() };
    let Some(minor) = minor else { return unknown(TITLE, format!("{name} is not a version this app can read.")) };
    if minor < FIXES_UNTIL[0].0 {
        return single(Level::Bad, format!("{name} gets no fixes any more. Update it, one version after the other."));
    }
    let Some((_, until)) = FIXES_UNTIL.iter().find(|(known, _)| *known == minor) else {
        return unknown(TITLE, format!("{name} is newer than this app knows."));
    };
    let left = until.parse::<NaiveDate>().map(|until| (until - today).num_days()).unwrap_or_default();
    match left {
        ..0 => single(Level::Bad, format!("{name} gets no fixes since {until}. Update it, one version after the other.")),
        0..=SOON_DAYS => single(Level::Warning, format!("{name} gets fixes until {until}: plan the update.")),
        _ => single(Level::Fine, format!("{name} gets fixes until {until}.")),
    }
}

fn reads_secrets(rules: &[PolicyRule]) -> bool {
    let has = |list: Option<&Vec<String>>, wanted: &[&str]| {
        list.is_some_and(|list| list.iter().any(|item| item == "*" || wanted.contains(&item.as_str())))
    };
    rules.iter().any(|rule| {
        // One named secret is what an application needs.
        rule.resource_names.as_ref().is_none_or(Vec::is_empty)
            && has(rule.api_groups.as_ref(), &[""])
            && has(rule.resources.as_ref(), &["secrets"])
            && has(Some(&rule.verbs), &["get", "list", "watch"])
    })
}

struct Roles {
    cluster_roles: Vec<ClusterRole>,
    cluster_bindings: Vec<ClusterRoleBinding>,
    roles: Vec<Role>,
    bindings: Vec<RoleBinding>,
}

fn who(subject: &Subject) -> String {
    match subject.kind.as_str() {
        "ServiceAccount" => format!("{}/{} (service account)", subject.namespace.as_deref().unwrap_or_default(), subject.name),
        kind => format!("{} ({})", subject.name, kind.to_lowercase()),
    }
}

/// Kubernetes' own users, and the accounts in its own namespaces.
fn built_in(subject: &Subject) -> bool {
    let everyone = ["system:authenticated", "system:unauthenticated", "system:anonymous", "system:serviceaccounts"];
    match subject.kind.as_str() {
        "ServiceAccount" => system(subject.namespace.as_deref().unwrap_or_default()),
        _ => subject.name.starts_with("system:") && !everyone.iter().any(|name| subject.name.starts_with(name)),
    }
}

fn others(roles: &Roles, wanted: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let cluster_readers: BTreeSet<&str> = roles
        .cluster_roles
        .iter()
        .filter(|r| reads_secrets(r.rules.as_deref().unwrap_or_default()))
        .filter_map(|r| r.metadata.name.as_deref())
        .collect();
    let readers: BTreeSet<(&str, &str)> = roles
        .roles
        .iter()
        .filter(|r| reads_secrets(r.rules.as_deref().unwrap_or_default()))
        .filter_map(|r| Some((r.metadata.namespace.as_deref()?, r.metadata.name.as_deref()?)))
        .collect();
    let subjects = |list: &Option<Vec<Subject>>| {
        list.iter().flatten().filter(|s| !built_in(s)).map(who).collect::<Vec<_>>()
    };
    let is_admin = |role: &RoleRef| role.kind == "ClusterRole" && role.name == "cluster-admin";
    let (mut admins, mut secrets) = (BTreeSet::new(), BTreeSet::new());
    for binding in &roles.cluster_bindings {
        if is_admin(&binding.role_ref) {
            admins.extend(subjects(&binding.subjects));
        } else if cluster_readers.contains(binding.role_ref.name.as_str()) {
            secrets.extend(subjects(&binding.subjects).into_iter().map(|who| format!("{who}: everywhere")));
        }
    }
    for binding in &roles.bindings {
        let namespace = binding.metadata.namespace.as_deref().unwrap_or_default();
        if !wanted(namespace) || system(namespace) {
            continue;
        }
        let role = &binding.role_ref;
        let reads = match role.kind.as_str() {
            "ClusterRole" => cluster_readers.contains(role.name.as_str()),
            _ => readers.contains(&(namespace, role.name.as_str())),
        };
        if reads {
            secrets.extend(subjects(&binding.subjects).into_iter().map(|who| format!("{who}: in {namespace}")));
        }
    }
    vec![
        listed(
            Level::Warning,
            "Who may do everything",
            "Bound to cluster-admin. Check that each of them needs it.",
            "Only Kubernetes itself is cluster admin.",
            admins,
        ),
        listed(
            Level::Warning,
            "Who may read secrets",
            "Every password and key in reach. An operator may need it, an application rarely does.",
            "Nobody but Kubernetes itself and cluster admins.",
            secrets,
        ),
    ]
}

async fn all<K>(client: &Client) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    tokio::time::timeout(ANSWER_WITHIN, Api::<K>::all(client.clone()).list(&ListParams::default()))
        .await
        .map_err(|_| format!("No answer in {} s", ANSWER_WITHIN.as_secs()))?
        .map(|list| list.items)
        .map_err(|e| e.to_string())
}

async fn may(client: &Client, verb: &str, group: &str, resource: &str) -> Result<bool, String> {
    let (api, params) = (Api::all(client.clone()), PostParams::default());
    let review = SelfSubjectAccessReview {
        spec: SelfSubjectAccessReviewSpec {
            resource_attributes: Some(ResourceAttributes {
                verb: Some(verb.to_string()),
                group: Some(group.to_string()),
                resource: Some(resource.to_string()),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let answer = tokio::time::timeout(ANSWER_WITHIN, api.create(&params, &review));
    let answer = answer.await.map_err(|_| "No answer".to_string())?.map_err(|e| e.to_string())?;
    Ok(answer.status.is_some_and(|s| s.allowed))
}

/// What a copy of the app's own token would open.
async fn own_rights(client: &Client) -> Finding {
    const TITLE: &str = "Rights of this app";
    let checks = [
        ("*", "*", "*", ""),
        ("list", "", "secrets", "Read every secret"),
        ("create", "", "pods/exec", "Run commands in containers"),
        ("patch", "apps", "deployments", "Change workloads, their images too"),
        ("delete", "", "persistentvolumeclaims", "Delete volumes"),
        ("delete", "", "namespaces", "Delete namespaces"),
        ("create", "rbac.authorization.k8s.io", "clusterrolebindings", "Hand out rights"),
    ];
    let answers = futures::future::join_all(checks.iter().map(|(verb, group, resource, _)| may(client, verb, group, resource))).await;
    let answers: Vec<bool> = match answers.into_iter().collect() {
        Ok(answers) => answers,
        Err(e) => return unknown(TITLE, e),
    };
    if answers[0] {
        return Finding {
            level: Level::Warning,
            title: TITLE.to_string(),
            detail: "It connects as cluster admin. Use the smaller account of deploy/panel-rbac.yaml, so that a stolen kubeconfig opens less.".to_string(),
            items: Vec::new(),
        };
    }
    let items = checks.iter().zip(answers).filter(|(_, yes)| *yes).map(|((.., text), _)| text.to_string()).collect();
    Finding { level: Level::Fine, title: TITLE.to_string(), detail: "An account of its own, with limits.".to_string(), items }
}

pub async fn check(client: &Client, namespaces: Option<&[String]>, inputs: &Inputs) -> Result<Vec<Finding>, String> {
    let wanted = |namespace: &str| namespaces.is_none_or(|list| list.iter().any(|n| n == namespace));
    let (info, policies, services, ingresses, own, cluster_roles, cluster_bindings, roles, bindings) = tokio::join!(
        client.apiserver_version(),
        config::network_policies(client, namespaces),
        all::<Service>(client),
        config::ingresses(client, namespaces),
        own_rights(client),
        all::<ClusterRole>(client),
        all::<ClusterRoleBinding>(client),
        all::<Role>(client),
        all::<RoleBinding>(client),
    );
    let info = info.map_err(|e| e.to_string())?;
    let minor = info.minor.trim_end_matches('+').parse().ok();
    let mut findings = vec![version(minor, &info.git_version, chrono::Utc::now().date_naive()), own];
    findings.extend(workloads(inputs, &wanted));
    findings.push(match policies {
        Ok(rules) => unprotected(inputs, &rules.into_iter().map(|r| r.namespace).collect(), &wanted),
        Err(e) => unknown("Namespaces without a network policy", e),
    });
    findings.push(match services {
        Ok(services) => open_services(&services, &wanted),
        Err(e) => unknown("Services open to the outside", e),
    });
    findings.push(match ingresses {
        Ok(ingresses) => listed(
            Level::Warning,
            "Websites without encryption",
            "An ingress without a tls part. It is fine when something in front of the cluster encrypts.",
            "Every ingress has a certificate.",
            ingresses
                .into_iter()
                .filter(|i| i.tls_secrets.is_empty() && !system(&i.namespace))
                .map(|i| format!("{}/{}: {}", i.namespace, i.name, i.hosts.join(", ")))
                .collect(),
        ),
        Err(e) => unknown("Websites without encryption", e),
    });
    match (cluster_roles, cluster_bindings, roles, bindings) {
        (Ok(cluster_roles), Ok(cluster_bindings), Ok(roles), Ok(bindings)) => {
            findings.extend(others(&Roles { cluster_roles, cluster_bindings, roles, bindings }, &wanted))
        }
        _ => findings.push(unknown(
            "Who else has rights",
            "This app may not read roles. deploy/panel-rbac.yaml has the optional role infra-panel-roles-reader for it.".to_string(),
        )),
    }
    findings.sort_by_key(|f| f.level);
    Ok(findings)
}

/// An image that runs: what to download, and the name it was started with.
#[derive(Debug, Clone, PartialEq)]
pub struct RunningImage {
    pub pull: String,
    pub name: String,
}

/// Each running image once, by its content where the node says so: a tag may have moved since.
pub fn running_images(inputs: &Inputs, namespaces: Option<&[String]>) -> Vec<RunningImage> {
    let mut images: BTreeMap<String, String> = BTreeMap::new();
    for pod in inputs.pods.iter().filter(|p| is_running(p)) {
        let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
        if namespaces.is_some_and(|list| !list.iter().any(|n| n == namespace)) {
            continue;
        }
        let ids: HashMap<&str, &str> = pod
            .status
            .iter()
            .flat_map(|s| s.container_statuses.iter().flatten())
            .map(|s| (s.name.as_str(), s.image_id.as_str()))
            .collect();
        for container in pod.spec.iter().flat_map(|s| &s.containers) {
            let Some(name) = &container.image else { continue };
            let id = ids.get(container.name.as_str()).map(|id| id.rsplit("://").next().unwrap_or(id));
            let pull = id.filter(|id| id.contains("@sha256:")).unwrap_or(name);
            images.entry(pull.to_string()).or_insert_with(|| name.clone());
        }
    }
    images.into_iter().map(|(pull, name)| RunningImage { pull, name }).collect()
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/security.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/feature/k8s/security.rs"]
mod feature_tests;
