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
