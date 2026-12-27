use super::*;
use super::tests::{find, yaml};
use std::sync::Arc;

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
