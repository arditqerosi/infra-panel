//! Changes a package with the app's own way of running Helm, against a throwaway cluster:
//!
//!   PANEL_TEST_KUBECONFIG   the throwaway cluster
//!   PANEL_TEST_HELM         the `helm` program; its folder must also be on the PATH

use super::change::{self, Wanted};
use super::compare::Effect;
use super::install;
use super::program::{waiting, words, Helm, Job};
use super::saved;
use super::source::{source, HelmSource};
use crate::charts;
use crate::db::DbPool;
use crate::cluster::model::Cluster;
use crate::cluster::remote_kubectl::RemoteKubectl;
use crate::live_tests;
use crate::pipeline::executor::Executor;
use crate::server::model::Server;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::{ConfigMap, Namespace, PersistentVolumeClaim};
use kube::api::{ApiResource, DeleteParams, DynamicObject, Patch, PatchParams};
use kube::core::GroupVersionKind;
use kube::Api;
use serde_json::json;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NAMESPACE: &str = "panel-test-change";
const OBJECTS: &str = r#"
apiVersion: v1
kind: ConfigMap
metadata: { name: web-notes }
data: { note: {{ .Values.note | quote }}, password: {{ .Values.password | quote }} }
---
apiVersion: v1
kind: PersistentVolumeClaim
metadata: { name: web-files }
spec: { accessModes: [ReadWriteOnce], resources: { requests: { storage: 1Mi } } }
---
apiVersion: apps/v1
kind: Deployment
metadata: { name: web }
spec:
  replicas: {{ .Values.copies }}
  progressDeadlineSeconds: 15
  selector: { matchLabels: { app: web } }
  template:
    metadata: { labels: { app: web } }
    spec:
      terminationGracePeriodSeconds: 0
      containers: [{ name: web, image: {{ .Values.image | quote }}, volumeMounts: [{ name: files, mountPath: /files }] }]
      volumes: [{ name: files, persistentVolumeClaim: { claimName: web-files } }]
"#;
const WIDE: &str = r#"
{{ if .Values.wide }}
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRole
metadata: { name: web-wide }
{{ end }}
"#;
const HOOK: &str = r#"
apiVersion: v1
kind: ConfigMap
metadata: { name: web-hook, annotations: { "helm.sh/hook": pre-install } }
"#;
const TYPES: &str = r#"
apiVersion: apiextensions.k8s.io/v1
kind: CustomResourceDefinition
metadata: { name: things.panel-test.example.com }
spec:
  group: panel-test.example.com
  scope: Namespaced
  names: { kind: Thing, plural: things, singular: thing }
  versions: [{ name: v1, served: true, storage: true, schema: { openAPIV3Schema: { type: object, description: VERSION } } }]
"#;

fn package(helm: &str, folder: &Path, version: &str) {
    let chart = folder.join("source");
    std::fs::create_dir_all(chart.join("templates")).unwrap();
    std::fs::create_dir_all(chart.join("crds")).unwrap();
    std::fs::write(chart.join("Chart.yaml"), format!("apiVersion: v2\nname: proof\nversion: {version}\ndescription: Only for a test\n")).unwrap();
    std::fs::write(chart.join("values.yaml"), "# Any text\nnote: default\npassword: ''\ncopies: 1\nimage: rancher/mirrored-pause:3.6\n").unwrap();
    std::fs::write(chart.join("templates/all.yaml"), OBJECTS).unwrap();
    std::fs::write(chart.join("templates/wide.yaml"), WIDE).unwrap();
    std::fs::write(chart.join("templates/hook.yaml"), HOOK).unwrap();
    std::fs::write(chart.join("crds/types.yaml"), TYPES.replace("VERSION", version)).unwrap();
    let run = |arguments: &[&str]| assert!(std::process::Command::new(helm).args(arguments).current_dir(folder).status().unwrap().success());
    run(&["package", "source"]);
    run(&["repo", "index", "."]);
}

/// Gives out the files of a folder, as a chart repository does.
async fn repository(folder: std::path::PathBuf) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut asked = [0; 4096];
            let length = socket.read(&mut asked).await.unwrap_or_default();
            let path = String::from_utf8_lossy(&asked[..length]).split(' ').nth(1).unwrap_or_default().trim_start_matches('/').to_string();
            let body = std::fs::read(folder.join(path)).unwrap_or_default();
            let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await;
            let _ = socket.write_all(&body).await;
        }
    });
    address
}

async fn read_again(pool: &DbPool) {
    let source = charts::repository::list(pool).await.unwrap().remove(0);
    let found = charts::fetch::look_up(&source.address, None).await;
    charts::repository::looked(pool, &source.id, &found).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn live_102_installs_updates_goes_back_and_removes() {
    let Ok(helm) = std::env::var("PANEL_TEST_HELM") else { return println!("SKIPPED: set PANEL_TEST_HELM") };
    let folder = std::env::temp_dir().join(format!("panel-charts-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    package(&helm, &folder, "1.0.0");
    let address = repository(folder.clone()).await;
    let pool = live_tests::pool().await;
    charts::service::add(&pool, &address, "", "").await.unwrap();

    let conn = live_tests::conn().await;
    let client = &conn.client;
    let mut wanted = Wanted {
        namespace: NAMESPACE.into(),
        name: "web".into(),
        source: HelmSource { source: address.clone(), chart: "proof".into() },
        version: "1.0.0".into(),
        settings: "note: \"on\"\npassword: \"2024_10\"\n".into(),
        overwrite: false,
        install: true,
    };
    let notes = || async { Api::<ConfigMap>::namespaced(client.clone(), NAMESPACE).get("web-notes").await.unwrap().data.unwrap() };

    // A project stays inside its namespaces, and this chart brings a cluster-wide object type
    let project = Cluster { part_of: Some("live".into()), namespaces: Some(NAMESPACE.into()), ..live_tests::cluster() };
    let project = crate::cluster::service::connect_once(&pool, project).await.unwrap();
    let refused = change::preview(&pool, &project, &Wanted { settings: "wide: true".into(), ..wanted.clone() }).await.unwrap_err();
    assert!(refused.contains("ClusterRole web-wide") && !refused.contains("ConfigMap"), "{refused}");
    assert!(change::preview(&pool, &project, &wanted).await.unwrap_err().contains("CustomResourceDefinition things"));
    let own = json!({ "apiVersion": "v1", "kind": "ConfigMap", "metadata": { "name": "a" } });
    let other = json!({ "apiVersion": "v1", "kind": "ConfigMap", "metadata": { "name": "b", "namespace": "other" } });
    assert_eq!(super::compare::outside(client, NAMESPACE, Some(&[NAMESPACE.to_string()]), &[own, other]).await, ["ConfigMap b"]);

    // Install
    let first = change::preview(&pool, &conn, &wanted).await.unwrap();
    assert!(first.revision == 0 && first.creates_namespace && first.changes.iter().all(|one| one.effect == Effect::Added), "{first:#?}");
    assert_eq!((first.changes.len(), first.readable.as_slice()), (3, ["password".to_string()].as_slice()));
    assert_eq!((first.hooks.as_slice(), first.new_types.len()), (["ConfigMap web-hook (pre-install)".to_string()].as_slice(), 1));
    assert!(!format!("{first:?}").contains("2024_10"));
    println!("{}", change::apply(&pool, &conn, &wanted, "The first", 0, &first.digest).await.unwrap());
    assert_eq!(notes().await["password"], "2024_10");
    assert_eq!(source(client, NAMESPACE, "web").await.unwrap(), Some(wanted.source.clone()));

    // A file with all packages
    let only = [NAMESPACE.to_string()];
    let open_file = saved::collect(client, Some(&only), false).await.unwrap();
    assert!(!serde_json::to_string(&open_file).unwrap().contains("2024_10"));
    let file = saved::collect(client, Some(&only), true).await.unwrap();
    assert_eq!((file.packages.len(), file.packages[0].settings["password"].as_str()), (1, Some("2024_10")));
    let view = saved::open(&pool, &conn, file).await.unwrap();
    assert!(view.packages[0].source_listed && view.packages[0].here.as_deref() == Some("1.0.0") && !view.packages[0].needs_passwords);
    let again = saved::wanted(&view.id, 0).unwrap();
    assert!(saved::install(&pool, &conn, &again).await.unwrap_err().contains("here already"));

    // Update: the password stays, though the window never had it
    assert!(change::preview(&pool, &conn, &wanted).await.unwrap_err().contains("here already"));
    wanted.install = false;
    package(&helm, &folder, "1.1.0");
    read_again(&pool).await;
    wanted.version = "1.1.0".into();
    wanted.settings = "note: two\npassword: (hidden)\n".into();
    let second = change::preview(&pool, &conn, &wanted).await.unwrap();
    let changed: Vec<_> = second.changes.iter().map(|one| (one.kind.as_str(), one.effect)).collect();
    assert_eq!((changed.as_slice(), second.same), ([("ConfigMap", Effect::Changed)].as_slice(), 2), "{second:#?}");
    assert_eq!(second.outdated_types, ["things.panel-test.example.com"]);
    assert!(!format!("{second:?}").contains("2024_10") && !second.large_jump && !second.overwrites);
    assert!(change::apply(&pool, &conn, &wanted, "", 0, &second.digest).await.unwrap_err().contains("since the preview"));
    assert!(change::apply(&pool, &conn, &wanted, "", 1, "other").await.unwrap_err().contains("another file"));
    change::apply(&pool, &conn, &wanted, "Says two", 1, &second.digest).await.unwrap();
    let now = notes().await;
    assert_eq!((now["note"].as_str(), now["password"].as_str()), ("two", "2024_10"));

    // Somebody changed the number of copies
    let scale = PatchParams { field_manager: Some("panel".into()), ..Default::default() };
    Api::<Deployment>::namespaced(client.clone(), NAMESPACE).patch_scale("web", &scale, &Patch::Merge(json!({ "spec": { "replicas": 2 } }))).await.unwrap();
    let stopped = change::preview(&pool, &conn, &wanted).await.unwrap();
    println!("{:?}", stopped.changes[0].conflict);
    assert!(stopped.changes[0].conflict.as_deref().unwrap().contains(".spec.replicas"));
    wanted.settings = "note: two\npassword: (hidden)\ncopies: 2\n".into();
    let agreed = change::preview(&pool, &conn, &wanted).await.unwrap();
    assert!(agreed.changes.iter().all(|one| one.conflict.is_none()), "{agreed:#?}");
    assert!(agreed.blocks_going_back[0].contains(".spec.replicas") && second.blocks_going_back.is_empty());

    // An update that cannot work goes back by itself
    let working = wanted.settings.clone();
    wanted.settings = format!("{working}image: localhost/never-there:1\n");
    wanted.overwrite = true;
    let bad = change::preview(&pool, &conn, &wanted).await.unwrap();
    let error = change::apply(&pool, &conn, &wanted, "", 2, &bad.digest).await.unwrap_err();
    println!("{error}");
    let after = change::installed(client, NAMESPACE, "web").await.unwrap().unwrap().release;
    assert_eq!((after.state.as_str(), after.revision), ("deployed", 4), "{after:?}");

    // Back to the first version
    let back = change::preview_back(&conn, NAMESPACE, "web", 1).await.unwrap();
    assert!(back.settings_after.contains("note: \"on\"") && !format!("{back:?}").contains("2024_10"));
    change::go_back(&pool, &conn, NAMESPACE, "web", 1, 4, false).await.unwrap();
    assert_eq!(notes().await["note"], "on");
    assert!(change::preview_back(&conn, NAMESPACE, "web", 3).await.unwrap_err().contains("did not work"));

    // One that k3s manages is left alone. `unmanaged` keeps k3s itself away from this one.
    let kind = ApiResource::from_gvk(&GroupVersionKind::gvk("helm.cattle.io", "v1", "HelmChart"));
    let k3s = Api::<DynamicObject>::namespaced_with(client.clone(), "kube-system", &kind);
    let object = json!({
        "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
        "metadata": { "name": "web", "annotations": { "helmcharts.cattle.io/unmanaged": "true" } },
        "spec": { "chart": "none", "targetNamespace": NAMESPACE },
    });
    k3s.patch("web", &PatchParams::apply("panel-test"), &Patch::Apply(&object)).await.unwrap();
    let refused = change::preview_removal(&conn, NAMESPACE, "web").await.unwrap_err();
    k3s.delete("web", &DeleteParams::default()).await.unwrap();
    // k3s may have put its mark on it, and does not take it off an unmanaged one.
    for _ in 0..30 {
        let _ = k3s.patch("web", &PatchParams::default(), &Patch::Merge(json!({ "metadata": { "finalizers": null } }))).await;
        if k3s.get_opt("web").await.unwrap().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    assert!(refused.contains("k3s manages web"), "{refused}");

    // Remove
    let removal = change::preview_removal(&conn, NAMESPACE, "web").await.unwrap();
    println!("{removal:?}");
    assert_eq!(removal.objects.len(), 3);
    assert!(removal.volumes.len() == 1 && removal.volumes[0].deleted && removal.types.is_empty());
    assert!(change::remove(&pool, &conn, NAMESPACE, "web", 5, "").await.unwrap_err().contains("Type web"));
    change::remove(&pool, &conn, NAMESPACE, "web", 5, "web").await.unwrap();
    assert!(change::installed(client, NAMESPACE, "web").await.unwrap().is_none());
    assert!(Api::<PersistentVolumeClaim>::namespaced(client.clone(), NAMESPACE).get_opt("web-files").await.unwrap().is_none());
    assert_eq!(source(client, NAMESPACE, "web").await.unwrap(), None);

    // Again, from the file
    saved::install(&pool, &conn, &again).await.unwrap();
    assert_eq!(notes().await["password"], "2024_10");
    let removal = change::preview_removal(&conn, NAMESPACE, "web").await.unwrap();
    change::remove(&pool, &conn, NAMESPACE, "web", removal.revision, "web").await.unwrap();

    // A Secret for a password
    let password = std::collections::BTreeMap::from([("password".to_string(), "2024_10".to_string())]);
    super::password::create(client, NAMESPACE, "web-login", password.clone()).await.unwrap();
    assert!(super::password::create(client, NAMESPACE, "web-login", password).await.unwrap_err().contains("already"));

    Api::<Namespace>::all(client.clone()).delete(NAMESPACE, &DeleteParams::default()).await.unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Over SSH, while somebody else cuts every connection:
/// PANEL_TEST_SSH_PORT and PANEL_TEST_SSH_KEY of a throwaway machine that has `helm` and
/// `/root/kube`; PANEL_TEST_SSH_CUT is a command that ends its connections.
#[tokio::test]
#[ignore]
async fn live_103_a_cut_connection_does_not_stop_helm() {
    let (Ok(port), Ok(key), Ok(cut)) = (std::env::var("PANEL_TEST_SSH_PORT"), std::env::var("PANEL_TEST_SSH_KEY"), std::env::var("PANEL_TEST_SSH_CUT")) else {
        return println!("SKIPPED: set PANEL_TEST_SSH_PORT, PANEL_TEST_SSH_KEY and PANEL_TEST_SSH_CUT");
    };
    let server: Server = serde_json::from_value(json!({
        "id": "proof", "name": "proof", "host": "127.0.0.1", "port": port.parse::<i32>().unwrap(), "username": "root", "auth_type": "key",
        "ssh_key_encrypted": std::fs::read(key).unwrap(), "password_encrypted": null, "monitored": false, "created_at": "",
    }))
    .unwrap();
    let executor = Executor::Ssh(Box::new(server), RemoteKubectl::File("/root/kube".into()));
    let helm = Helm::find(&executor).await.unwrap();

    let program = std::env::var("PANEL_TEST_HELM").unwrap();
    let folder = std::env::temp_dir().join(format!("panel-charts-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    package(&program, &folder, "1.0.0");
    let chart = std::fs::read(folder.join("proof-1.0.0.tgz")).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let namespace = "panel-test-ssh";
    let mut arguments = words(&["install", "web", "chart.tgz", "--namespace", namespace, "--create-namespace", "--values", "-", "--rollback-on-failure"]);
    arguments.extend(waiting());
    // The image does not exist, so Helm needs about 15 s until it goes back.
    let job = Job { arguments, chart: Some(chart), settings: "password: hunter2\nimage: localhost/never-there:1\n".into(), secrets: Vec::new() };
    let cutting = async {
        for _ in 0..3 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            assert!(tokio::process::Command::new("sh").args(["-c", &cut]).status().await.unwrap().success(), "nothing was cut");
        }
    };
    let (result, ()) = tokio::join!(helm.change(&job), cutting);
    let error = result.unwrap_err();
    println!("{error}");
    assert!(error.contains("Progress deadline exceeded") && !error.contains("hunter2"));

    let client = &live_tests::conn().await.client;
    assert!(change::installed(client, namespace, "web").await.unwrap().is_none(), "a failed install left something");
    let left = executor.run("ls -d /tmp/deployment-helm.* 2>/dev/null; grep -rl hunter2 /tmp /root 2>/dev/null; true").await.unwrap();
    assert_eq!(left.stdout, "");
    Api::<Namespace>::all(client.clone()).delete(namespace, &DeleteParams::default()).await.unwrap();
}

/// The ready choices of the app with their real charts. PANEL_TEST_CHOICES is
/// `PACKAGE_CHOICES` of src/lib/packageChoices.ts as JSON; PANEL_TEST_INSTALL names the charts to
/// install and remove again. The others only get a preview.
#[tokio::test]
#[ignore]
async fn live_104_the_ready_choices_work() {
    #[derive(serde::Deserialize)]
    struct Choice {
        source: HelmSource,
        namespace: String,
        settings: String,
    }
    let Ok(file) = std::env::var("PANEL_TEST_CHOICES") else { return println!("SKIPPED: set PANEL_TEST_CHOICES") };
    let install = std::env::var("PANEL_TEST_INSTALL").unwrap_or_default();
    let choices: Vec<Choice> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let pool = live_tests::pool().await;
    let conn = live_tests::conn().await;
    for Choice { source, namespace, settings } in choices {
        charts::service::add(&pool, &source.source, "", "").await.unwrap();
        let version = charts::service::chart(&pool, &source.source, &source.chart).await.unwrap().versions[0].version.clone();
        let wanted = Wanted { namespace: namespace.clone(), name: source.chart.clone(), source: source.clone(), version, settings, overwrite: false, install: true };
        let preview = change::preview(&pool, &conn, &wanted).await.unwrap_or_else(|e| panic!("{}: {e}", source.chart));
        println!("{} {}: {} objects, readable {:?}, not checked {:?}", source.chart, wanted.version, preview.changes.len(), preview.readable, preview.not_checked);
        assert!(preview.changes.iter().all(|one| one.effect == Effect::Added && one.conflict.is_none()));
        if !install.split(',').any(|name| name == source.chart) {
            continue;
        }
        let started = std::time::Instant::now();
        change::apply(&pool, &conn, &wanted, "", 0, &preview.digest).await.unwrap_or_else(|e| panic!("{}: {e}", source.chart));
        let wanted = Wanted { install: false, ..wanted };
        let again = change::preview(&pool, &conn, &wanted).await.unwrap();
        println!("  installed in {:?}; the same again changes {:?}", started.elapsed(), again.changes.iter().map(|one| format!("{:?} {} {} {:?}", one.effect, one.kind, one.name, one.conflict)).collect::<Vec<_>>());
        let removal = change::preview_removal(&conn, &namespace, &source.chart).await.unwrap();
        println!("  shared {}, types {}, kept {}", removal.shared, removal.types.len(), removal.kept.len());
        change::remove(&pool, &conn, &namespace, &source.chart, removal.revision, &source.chart).await.unwrap();
    }
}

/// Installs the program for real, so only on a throwaway Linux without `helm`: PANEL_TEST_SSH_KEY,
/// PANEL_TEST_SSH_PORT, and PANEL_TEST_SSH_USER, who may use sudo without a password.
/// PANEL_TEST_SSH_WEAK is a user who may not.
#[tokio::test]
#[ignore]
async fn live_115_puts_helm_on_a_server() {
    let variable = |name: &str| std::env::var(format!("PANEL_TEST_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user), Ok(weak)) = (variable("PORT"), variable("KEY"), variable("USER"), variable("WEAK")) else {
        return println!("SKIPPED: set PANEL_TEST_SSH_PORT, PANEL_TEST_SSH_KEY, PANEL_TEST_SSH_USER and PANEL_TEST_SSH_WEAK");
    };
    let executor = |user: &str| {
        let server: Server = serde_json::from_value(json!({
            "id": "proof", "name": "proof", "host": "127.0.0.1", "port": port.parse::<i32>().unwrap(), "username": user, "auth_type": "key",
            "ssh_key_encrypted": std::fs::read(&key).unwrap(), "password_encrypted": null, "monitored": false, "created_at": "",
        }))
        .unwrap();
        Executor::Ssh(Box::new(server), RemoteKubectl::File("/root/kube".into()))
    };
    let refused = install::install(&executor(&weak)).await.unwrap_err();
    assert!(refused.contains("needs root"), "{refused}");

    let executor = executor(&user);
    assert!(install::state(&executor).await.unwrap().offered.is_some(), "helm is already there");
    println!("{:?}", install::install(&executor).await.unwrap());
    assert!(Helm::find(&executor).await.is_ok());
    let again = install::install(&executor).await.unwrap_err();
    assert!(again.contains("Nothing was changed"), "{again}");
    let left = executor.run("ls -d /tmp/tmp.* /usr/local/bin/helm.new 2>/dev/null; true").await.unwrap();
    assert_eq!(left.stdout, "");
}
