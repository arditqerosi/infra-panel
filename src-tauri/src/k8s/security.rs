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

fn workloads(inputs: &Inputs, wanted: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let owners = replicaset_owners(&inputs.replicasets);
    // The pods of one workload are alike.
    let mut specs: BTreeMap<String, &PodSpec> = BTreeMap::new();
    for pod in inputs.pods.iter().filter(|p| is_running(p)) {
        let namespace = pod.metadata.namespace.as_deref().unwrap_or_default();
        if let (true, false, Some(spec)) = (wanted(namespace), system(namespace), &pod.spec) {
            specs.insert(pod_workload_id(pod, &owners), spec);
        }
    }
    let (mut node, mut host, mut paths, mut own_node_paths) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), false);
    let (mut root, mut memory, mut ready, mut tags) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for (id, spec) in &specs {
        let Ok((kind, namespace, name)) = split_id(id) else { continue };
        let name = format!("{namespace}/{name}");
        for container in spec.containers.iter().chain(spec.init_containers.iter().flatten()) {
            if owns_node(container) {
                node.insert(format!("{name}: {}", container.name));
            }
            if let Some(why) = may_be_root(spec, container) {
                root.insert(format!("{name}: {} ({why})", container.name));
            }
            if let Some(image) = container.image.as_deref().filter(|image| unpinned(image)) {
                tags.insert(format!("{name}: {image}"));
            }
        }
        for container in &spec.containers {
            if container.resources.as_ref().and_then(|r| r.limits.as_ref()).is_none_or(|l| !l.contains_key("memory")) {
                memory.insert(format!("{name}: {}", container.name));
            }
        }
        if matches!(kind, "Deployment" | "StatefulSet") && spec.containers.iter().all(|c| c.readiness_probe.is_none()) {
            ready.insert(name.clone());
        }
        let shares: Vec<&str> = [(spec.host_network, "network"), (spec.host_pid, "processes"), (spec.host_ipc, "shared memory")]
            .into_iter()
            .filter_map(|(on, what)| (on == Some(true)).then_some(what))
            .collect();
        if !shares.is_empty() {
            host.insert(format!("{name}: {}", shares.join(", ")));
        }
        for path in spec.volumes.iter().flatten().filter_map(|v| v.host_path.as_ref()).map(|h| h.path.as_str()) {
            let trimmed = if path == "/" { path } else { path.trim_end_matches('/') };
            own_node_paths |= NODE_PATHS.contains(&trimmed) || trimmed.ends_with(".sock");
            paths.insert(format!("{name}: {path}"));
        }
    }
    vec![
        listed(
            Level::Bad,
            "Containers with full power over their node",
            "Privileged, or with a right that comes to the same. Whoever breaks into one has the node and everything on it.",
            "No application runs privileged.",
            node,
        ),
        listed(
            if own_node_paths { Level::Bad } else { Level::Warning },
            "Folders of the node inside containers",
            "A hostPath volume reaches out of the container. A socket or a system folder is as good as the whole node.",
            "No application mounts a folder of the node.",
            paths,
        ),
        listed(
            Level::Warning,
            "Containers that share the node's network or processes",
            "They pass by the network policies and see what others on the node do.",
            "Every application keeps to its own network and processes.",
            host,
        ),
        listed(
            Level::Warning,
            "Containers that run as root, or may",
            "Set runAsNonRoot: true, or a runAsUser above 0. Without either the image decides.",
            "No application runs as root.",
            root,
        ),
        listed(
            Level::Warning,
            "Containers without a memory limit",
            "One leak can take the memory of the whole node, and others are stopped for it.",
            "Every container has a memory limit.",
            memory,
        ),
        listed(
            Level::Warning,
            "Workloads without a readiness check",
            "A new version gets visitors before it can answer, and a broken one counts as rolled out.",
            "Every workload says when it is ready.",
            ready,
        ),
        listed(
            Level::Warning,
            "Images without a fixed version",
            "latest or no tag: a restart can bring another version, and a rollback brings back the same one.",
            "Every image names its version.",
            tags,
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
mod tests {
    use super::*;
    use std::sync::Arc;

    fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
        serde_norway::from_str(text).unwrap()
    }

    fn pod(namespace: &str, name: &str, spec: &str) -> Arc<Pod> {
        Arc::new(yaml(&format!(
            "metadata: {{ name: {name}-0, namespace: {namespace}, ownerReferences: [{{ apiVersion: apps/v1, kind: StatefulSet, name: {name}, uid: x }}] }}\nspec: {spec}"
        )))
    }

    fn find<'a>(findings: &'a [Finding], title: &str) -> &'a Finding {
        findings.iter().find(|f| f.title.contains(title)).unwrap_or_else(|| panic!("{title}"))
    }

    #[test]
    fn a_careless_workload_is_named_and_a_careful_one_is_not() {
        let inputs = Inputs {
            pods: vec![
                pod("shop", "bad", "{ hostNetwork: true, volumes: [{ name: d, hostPath: { path: /var/run/docker.sock } }], containers: [{ name: main, image: 'registry:5000/app', securityContext: { privileged: true } }] }"),
                pod("shop", "good", "{ securityContext: { runAsNonRoot: true }, containers: [{ name: main, image: 'app:1', resources: { limits: { memory: 1Gi } }, readinessProbe: { tcpSocket: { port: 80 } } }] }"),
                pod("kube-system", "proxy", "{ hostNetwork: true, containers: [{ name: main, image: x, securityContext: { privileged: true } }] }"),
            ],
            ..Default::default()
        };
        let findings = workloads(&inputs, &|_| true);
        for title in ["full power", "Folders", "share the node", "root", "memory limit", "readiness", "fixed version"] {
            let found = find(&findings, title);
            assert_eq!(found.items.len(), 1, "{found:?}");
            assert!(found.items[0].starts_with("shop/bad"), "{found:?}");
        }
        assert_eq!(find(&findings, "Folders").level, Level::Bad);
        assert!(workloads(&inputs, &|n| n == "other").iter().all(|f| f.level == Level::Fine));
        assert_eq!(unprotected(&inputs, &BTreeSet::new(), &|_| true).items, vec!["shop"]);
    }

    #[test]
    fn root_is_seen_through_the_pod_and_the_container() {
        let root = |spec: &str| {
            let spec: PodSpec = yaml(spec);
            may_be_root(&spec, &spec.containers[0]).is_some()
        };
        assert!(root("{ containers: [{ name: a }] }"));
        assert!(!root("{ securityContext: { runAsUser: 1000 }, containers: [{ name: a }] }"));
        assert!(root("{ securityContext: { runAsNonRoot: true }, containers: [{ name: a, securityContext: { runAsUser: 0 } }] }"));
        assert!(unpinned("registry:5000/app") && unpinned("app:latest") && !unpinned("app:1") && !unpinned("app@sha256:x"));
    }

    #[test]
    fn a_database_open_to_the_outside_is_bad_and_a_website_is_not() {
        let service = |spec: &str| yaml::<Service>(&format!("metadata: {{ name: s, namespace: shop }}\nspec: {spec}"));
        let web = service("{ type: LoadBalancer, ports: [{ port: 443 }] }");
        let database = service("{ type: NodePort, ports: [{ port: 5432, nodePort: 30432 }] }");
        assert_eq!(open_services(&[web.clone(), service("{ ports: [{ port: 5432 }] }")], &|_| true).level, Level::Fine);
        let found = open_services(&[web, database], &|_| true);
        assert_eq!((found.level, found.items), (Level::Bad, vec!["shop/s: NodePort, port 30432, PostgreSQL".to_string()]));
    }

    #[test]
    fn an_old_version_is_told_before_it_ends() {
        let level = |minor, day: &str| version(Some(minor), "v", day.parse().unwrap()).level;
        assert_eq!(level(35, "2026-10-01"), Level::Fine);
        assert_eq!(level(35, "2027-01-15"), Level::Warning);
        assert_eq!(level(35, "2027-03-01"), Level::Bad);
        assert_eq!(level(20, "2026-10-01"), Level::Bad);
        assert_eq!(level(99, "2026-10-01"), Level::Unknown);
    }

    #[test]
    fn rights_of_others_leave_kubernetes_out() {
        let roles = Roles {
            cluster_roles: vec![yaml("metadata: { name: peek }\nrules: [{ apiGroups: [''], resources: ['*'], verbs: [get] }]")],
            cluster_bindings: vec![
                yaml("metadata: { name: a }\nroleRef: { apiGroup: x, kind: ClusterRole, name: cluster-admin }\nsubjects: [{ kind: Group, name: 'system:masters' }, { kind: User, name: ann }, { kind: Group, name: 'system:authenticated' }]"),
                yaml("metadata: { name: b }\nroleRef: { apiGroup: x, kind: ClusterRole, name: peek }\nsubjects: [{ kind: ServiceAccount, name: app, namespace: shop }]"),
            ],
            roles: vec![yaml("metadata: { name: one, namespace: shop }\nrules: [{ apiGroups: [''], resources: [secrets], resourceNames: [own], verbs: [get] }]")],
            bindings: vec![yaml("metadata: { name: c, namespace: shop }\nroleRef: { apiGroup: x, kind: Role, name: one }\nsubjects: [{ kind: User, name: bob }]")],
        };
        let findings = others(&roles, &|_| true);
        assert_eq!(findings[0].items, vec!["ann (user)", "system:authenticated (group)"]);
        assert_eq!(findings[1].items, vec!["shop/app (service account): everywhere"]);
    }

    #[test]
    fn images_are_named_by_content_and_once() {
        let mut first = (*pod("shop", "a", "{ containers: [{ name: main, image: 'nginx:1' }, { name: side, image: 'own:2' }] }")).clone();
        first.status = Some(yaml(
            "containerStatuses: [{ name: main, image: x, imageID: 'docker-pullable://docker.io/library/nginx@sha256:aa', ready: true, restartCount: 0 }, { name: side, image: x, imageID: 'sha256:bb', ready: true, restartCount: 0 }]",
        ));
        let pods = vec![Arc::new(first.clone()), Arc::new(first)];
        let images = running_images(&Inputs { pods, ..Default::default() }, None);
        assert_eq!(images.iter().map(|i| (i.pull.as_str(), i.name.as_str())).collect::<Vec<_>>(), vec![("docker.io/library/nginx@sha256:aa", "nginx:1"), ("own:2", "own:2")]);
    }

    /// Reads as PANEL_TEST_PANEL_KUBECONFIG (deploy/panel-rbac.yaml without the optional roles) and
    /// as the cluster's admin. PANEL_TEST_DOCKER_SSH_* is a server with Docker, for the images.
    #[tokio::test]
    #[ignore]
    async fn live_40_finds_a_careless_workload_and_scans_its_image() {
        use crate::cluster::service::connect_once;
        use crate::live_tests;
        use crate::server::{images, service};
        use k8s_openapi::api::core::v1::Namespace;
        use kube::api::DeleteParams;
        let Ok(path) = std::env::var("PANEL_TEST_PANEL_KUBECONFIG") else { return };
        const IMAGE: &str = "nginx:1.21-alpine";
        let pool = live_tests::pool().await;
        let admin = live_tests::conn().await;
        let namespaces = Api::<Namespace>::all(admin.client.clone());
        namespaces.create(&PostParams::default(), &yaml("metadata: { name: panel-careless }")).await.unwrap();
        let pods = Api::<Pod>::namespaced(admin.client.clone(), "panel-careless");
        let careless = "metadata: { name: careless }
spec: { hostNetwork: true, terminationGracePeriodSeconds: 1, volumes: [{ name: etc, hostPath: { path: /etc } }], containers: [{ name: main, image: 'nginx:1.21-alpine', command: [sleep, '900'], securityContext: { privileged: true }, volumeMounts: [{ name: etc, mountPath: /node }] }] }";
        pods.create(&PostParams::default(), &yaml(careless)).await.unwrap();
        let services = Api::<Service>::namespaced(admin.client.clone(), "panel-careless");
        services.create(&PostParams::default(), &yaml("metadata: { name: db }\nspec: { type: NodePort, selector: { a: b }, ports: [{ port: 5432 }] }")).await.unwrap();

        let cluster = crate::cluster::model::Cluster { kubeconfig_path: Some(path), context: None, ..live_tests::cluster() };
        let panel = Arc::new(connect_once(&pool, cluster).await.unwrap());
        let watches = crate::k8s::watch::WatchManager::default();
        let watch = watches.ensure(panel.clone(), Arc::new(crate::events::testing::Collector::default())).await;
        let only = ["panel-careless".to_string()];
        let mut running = Vec::new();
        for _ in 0..60 {
            running = running_images(&watch.inputs(), Some(&only));
            if running.first().is_some_and(|i| i.pull.contains("@sha256:")) {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let as_panel = check(&panel.client, None, &watch.inputs()).await;
        let as_admin = check(&admin.client, None, &watch.inputs()).await;
        namespaces.delete("panel-careless", &DeleteParams::default()).await.unwrap();

        let as_panel = as_panel.unwrap();
        println!("{as_panel:#?}\n{running:?}");
        for title in ["full power", "Folders", "open to the outside"] {
            assert_eq!(find(&as_panel, title).level, Level::Bad, "{title}");
        }
        assert_eq!(find(&as_panel, "network policy").level, Level::Warning);
        assert_eq!(find(&as_panel, "Who else").level, Level::Unknown);
        let own = find(&as_panel, "Rights of this app");
        assert!(own.level == Level::Fine && !own.items.iter().any(|i| i.contains("secret") || i.contains("Delete")), "{own:?}");
        let as_admin = as_admin.unwrap();
        assert_eq!(find(&as_admin, "Rights of this app").level, Level::Warning);
        println!("{:?}\n{:?}", find(&as_admin, "do everything"), find(&as_admin, "read secrets"));

        let Some(server) = live_tests::docker_server(&pool).await else { return };
        let session = service::ssh_session_long_lived(&server).await.unwrap();
        let ssh = service::ssh_connect(&server).await.unwrap();
        let left = "ls -d /tmp/panel-scan* 2>/dev/null; docker volume ls -q | grep panel-scan; docker ps -a --format '{{.Names}}' | grep panel-scan; docker image ls --digests | sort; true";
        let before = ssh.execute(left).await.unwrap();
        let mut wanted: Vec<_> = running.iter().map(|i| images::WantedImage { pull: i.pull.clone(), name: i.name.clone(), saved_login: false }).collect();
        wanted.push(images::WantedImage { pull: "localhost:1/none:1".into(), name: "localhost:1/none:1".into(), saved_login: true });
        let login = Some(("localhost:1".to_string(), "user".to_string(), "sample".to_string()));
        let scans = images::scan_list(&session, wanted, login, Default::default(), |text| println!("{text}")).await.unwrap();
        for scan in &scans {
            println!("{}: {} found, {:?}", scan.image, scan.vulnerabilities.len(), scan.error);
        }
        assert_eq!(scans.len(), 2);
        let nginx = scans.iter().find(|s| s.image.contains(IMAGE)).unwrap();
        assert!(nginx.error.is_none() && nginx.vulnerabilities.iter().any(|v| v.severity == "CRITICAL"));
        assert!(scans.iter().any(|s| s.error.as_deref().is_some_and(|e| e.contains("could not download"))));
        assert_eq!(ssh.execute(left).await.unwrap(), before, "nothing stays on the server");
    }
}
