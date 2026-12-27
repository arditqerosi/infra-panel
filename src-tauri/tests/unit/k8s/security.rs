use super::*;
use std::sync::Arc;

pub(super) fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

fn pod(namespace: &str, name: &str, spec: &str) -> Arc<Pod> {
    Arc::new(yaml(&format!(
        "metadata: {{ name: {name}-0, namespace: {namespace}, ownerReferences: [{{ apiVersion: apps/v1, kind: StatefulSet, name: {name}, uid: x }}] }}\nspec: {spec}"
    )))
}

pub(super) fn find<'a>(findings: &'a [Finding], title: &str) -> &'a Finding {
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
