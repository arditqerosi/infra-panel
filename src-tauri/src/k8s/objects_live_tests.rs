//! Services, ConfigMaps, quotas and Helm releases against a real cluster, with the rights of
//! deploy/panel-rbac.yaml. They need two kubeconfigs, and skip themselves without the second:
//!
//!   PANEL_TEST_KUBECONFIG         an admin, who makes the objects and grants the optional roles
//!   PANEL_TEST_PANEL_KUBECONFIG   the panel's own service account, which does everything else

use crate::cluster::model::Cluster;
use crate::cluster::service::{connect_once, ClusterConn};
use crate::k8s::configmap::{self, Changes};
use crate::k8s::{helm, quotas, services};
use crate::live_tests;
use k8s_openapi::api::core::v1::{ConfigMap, LimitRange, Namespace, Pod, ResourceQuota, Secret, Service};
use k8s_openapi::api::rbac::v1::ClusterRoleBinding;
use kube::api::{DeleteParams, Patch, PatchParams};
use kube::{Api, Client};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

struct Bench {
    admin: Arc<ClusterConn>,
    panel: ClusterConn,
    namespace: &'static str,
}

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

async fn panel(read_only: bool) -> Option<ClusterConn> {
    let path = std::env::var("PANEL_TEST_PANEL_KUBECONFIG").ok()?;
    let cluster = Cluster { kubeconfig_path: Some(path), context: None, read_only, ..live_tests::cluster() };
    Some(connect_once(&live_tests::pool().await, cluster).await.unwrap())
}

impl Bench {
    /// `None` when the tests are not set up. The optional role is not granted yet.
    async fn new(namespace: &'static str) -> Option<Bench> {
        let bench = Bench { panel: panel(false).await?, admin: live_tests::conn().await, namespace };
        bench.revoke().await;
        let text = format!("{{ apiVersion: v1, kind: Namespace, metadata: {{ name: {namespace} }} }}");
        let namespaces = Api::<Namespace>::all(bench.admin.client.clone());
        // An earlier run may still be going away.
        for _ in 0..60 {
            let left = namespaces.get_opt(namespace).await.unwrap();
            if left.is_none_or(|n| n.metadata.deletion_timestamp.is_none()) {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        bench.apply_to(namespaces, &text).await;
        Some(bench)
    }

    async fn apply_to<K>(&self, api: Api<K>, text: &str)
    where
        K: kube::Resource + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
    {
        let object: serde_json::Value = yaml(text);
        let name = object["metadata"]["name"].as_str().unwrap();
        api.patch(name, &PatchParams::apply("panel-test").force(), &Patch::Apply(&object)).await.unwrap();
    }

    async fn apply<K>(&self, text: &str)
    where
        K: kube::Resource<Scope = k8s_openapi::NamespaceResourceScope, DynamicType = ()> + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
    {
        self.apply_to(Api::<K>::namespaced(self.admin.client.clone(), self.namespace), text).await;
    }

    async fn grant(&self, role: &str) {
        let text = format!(
            "{{ apiVersion: rbac.authorization.k8s.io/v1, kind: ClusterRoleBinding, metadata: {{ name: {} }},
  roleRef: {{ apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: {role} }},
  subjects: [{{ kind: ServiceAccount, name: infra-panel, namespace: infra-panel }}] }}",
            self.namespace
        );
        self.apply_to(Api::<ClusterRoleBinding>::all(self.admin.client.clone()), &text).await;
        // The cluster takes a moment to know about a new binding.
        tokio::time::sleep(Duration::from_secs(2)).await;
    }

    async fn revoke(&self) {
        let _ = Api::<ClusterRoleBinding>::all(self.admin.client.clone()).delete(self.namespace, &DeleteParams::default()).await;
    }

    async fn clean_up(&self) {
        self.revoke().await;
        Api::<Namespace>::all(self.admin.client.clone()).delete(self.namespace, &DeleteParams::default()).await.unwrap();
    }

    fn only(&self) -> [String; 1] {
        [self.namespace.to_string()]
    }
}

/// An identity that has no rights at all.
async fn nobody() -> Client {
    let kubeconfig = kube::config::Kubeconfig::read_from(std::env::var("PANEL_TEST_KUBECONFIG").unwrap()).unwrap();
    let mut config = kube::Config::from_custom_kubeconfig(kubeconfig, &Default::default()).await.unwrap();
    config.auth_info.impersonate = Some("nobody".to_string());
    Client::try_from(config).unwrap()
}

#[tokio::test]
#[ignore]
async fn live_60_lists_services_and_quotas() {
    let Some(bench) = Bench::new("panel-objects-services").await else { return };
    let pod = |name: &str, probe: &str| {
        format!(
            "{{ apiVersion: v1, kind: Pod, metadata: {{ name: {name}, labels: {{ app: {name} }} }}, spec: {{ terminationGracePeriodSeconds: 1,
  containers: [{{ name: main, image: 'alpine:3', imagePullPolicy: IfNotPresent, command: [sleep, '600'],
    readinessProbe: {{ exec: {{ command: ['{probe}'] }}, periodSeconds: 1 }},
    resources: {{ requests: {{ cpu: 10m, memory: 16Mi }}, limits: {{ cpu: 50m, memory: 32Mi }} }} }}] }} }}"
        )
    };
    let service = |name: &str| {
        format!("{{ apiVersion: v1, kind: Service, metadata: {{ name: {name} }}, spec: {{ selector: {{ app: {name} }}, ports: [{{ name: http, port: 80, targetPort: 8080 }}] }} }}")
    };
    bench
        .apply::<ResourceQuota>("{ apiVersion: v1, kind: ResourceQuota, metadata: { name: small }, spec: { hard: { pods: '2', requests.memory: 1Gi } } }")
        .await;
    bench
        .apply::<LimitRange>("{ apiVersion: v1, kind: LimitRange, metadata: { name: defaults }, spec: { limits: [{ type: Container, default: { memory: 64Mi } }] } }")
        .await;
    bench.apply::<Pod>(&pod("good", "true")).await;
    bench.apply::<Pod>(&pod("sick", "false")).await;
    for name in ["good", "sick", "empty"] {
        bench.apply::<Service>(&service(name)).await;
    }

    let client = &bench.panel.client;
    let mut seen = services::list(client, Some(&bench.only())).await.unwrap();
    for _ in 0..60 {
        let settled = |name: &str, ready: bool| {
            let found = seen.services.iter().find(|s| s.name == name).unwrap();
            found.pods.iter().flatten().any(|p| p.name == name && p.ready == ready)
        };
        if settled("good", true) && settled("sick", false) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        seen = services::list(client, Some(&bench.only())).await.unwrap();
    }
    println!("{seen:#?}");
    let found = quotas::list(client, Some(&bench.only())).await;
    println!("{found:#?}");
    let refused_services = services::list(&nobody().await, None).await;
    let refused_quotas = quotas::list(&nobody().await, None).await;
    bench.clean_up().await;

    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
    let problems: Vec<_> = seen.services.iter().map(|s| (s.name.as_str(), s.problem.as_deref())).collect();
    assert_eq!(
        problems,
        [("empty", Some("No running pod matches its selector")), ("sick", Some("Its only pod is not ready")), ("good", None)]
    );
    assert_eq!(seen.services[2].ports, ["TCP/80 → 8080 (http)"]);

    let small = &found.quotas.unwrap()[0];
    let find = |name: &str| small.uses.iter().find(|u| u.resource == name).unwrap();
    assert_eq!((find("pods").percent, find("pods").near_full), (Some(100.0), true));
    assert_eq!((find("requests.memory").used.as_deref(), find("requests.memory").near_full), (Some("32Mi"), false));
    assert_eq!(found.limits.unwrap()[0].default_limit.as_deref(), Some("64Mi"));

    let refused = refused_services.unwrap_err();
    assert!(refused.starts_with("The panel may not list services.") && refused.contains("panel-rbac.yaml"), "{refused}");
    assert!(refused_quotas.quotas.is_none() && refused_quotas.limits.is_none(), "a refusal is not an empty list");
    assert_eq!(refused_quotas.errors.len(), 2);
}

#[tokio::test]
#[ignore]
async fn live_61_changes_a_configmap_and_refuses_to_overwrite() {
    let Some(bench) = Bench::new("panel-objects-config").await else { return };
    let namespace = bench.namespace;
    let pool = live_tests::pool().await;
    // No `apply`: it would own the fields, and this map is changed from two sides.
    let maps = Api::<ConfigMap>::namespaced(bench.admin.client.clone(), namespace);
    for name in ["settings", "fixed"] {
        let _ = maps.delete(name, &DeleteParams::default()).await;
        let mut map: ConfigMap = yaml("{ metadata: { labels: { keep: me } }, data: { app.conf: \"a=1\\n\", old: x, same: y }, binaryData: { logo: 3q2+7w== } }");
        map.metadata.name = Some(name.to_string());
        map.immutable = (name == "fixed").then_some(true);
        maps.create(&Default::default(), &map).await.unwrap();
    }
    let value = |text: &str| Some(text.to_string());
    let changes = Changes::from([
        ("app.conf".to_string(), value("a=TOP-SECRET\n")),
        ("new".to_string(), value("n")),
        ("old".to_string(), None),
    ]);

    let conn = &bench.panel;
    let opened = configmap::read(&conn.client, namespace, "settings").await.unwrap();
    assert_eq!((opened.data["app.conf"].as_str(), opened.binary[0].name.as_str(), opened.binary[0].bytes), ("a=1\n", "logo", 4));
    let refused = configmap::change(&pool, conn, namespace, "settings", &opened.version, &changes, false).await.unwrap_err();
    assert!(refused.contains("infra-panel-configmap-editor"), "{refused}");

    bench.grant("infra-panel-configmap-editor").await;
    let checked = configmap::change(&pool, conn, namespace, "settings", &opened.version, &changes, true).await.unwrap();
    assert_eq!(checked.data["app.conf"], "a=TOP-SECRET\n");
    let untouched = configmap::read(&conn.client, namespace, "settings").await.unwrap();
    assert_eq!((untouched.version, untouched.data.len()), (opened.version.clone(), 3), "a check changes nothing");

    let read_only = panel(true).await.unwrap();
    for dry_run in [true, false] {
        let refused = configmap::change(&pool, &read_only, namespace, "settings", &opened.version, &changes, dry_run).await;
        assert!(refused.unwrap_err().contains("read-only"));
    }

    // Somebody else is faster, with a key that this change does not touch.
    maps.patch("settings", &PatchParams::default(), &Patch::Merge(json!({ "data": { "same": "theirs" } }))).await.unwrap();
    let conflict = configmap::change(&pool, conn, namespace, "settings", &opened.version, &changes, false).await.unwrap_err();
    assert!(conflict.contains("Somebody changed"), "{conflict}");
    let again = configmap::read(&conn.client, namespace, "settings").await.unwrap();
    assert_eq!((again.data["app.conf"].as_str(), again.data["same"].as_str()), ("a=1\n", "theirs"));

    configmap::change(&pool, conn, namespace, "settings", &again.version, &changes, false).await.unwrap();
    let saved = maps.get("settings").await.unwrap();
    let data = saved.data.unwrap();
    assert_eq!(data.keys().collect::<Vec<_>>(), ["app.conf", "new", "same"]);
    assert_eq!((data["app.conf"].as_str(), data["same"].as_str()), ("a=TOP-SECRET\n", "theirs"));
    assert_eq!(saved.binary_data.unwrap()["logo"].0, [0xde, 0xad, 0xbe, 0xef]);
    assert_eq!(saved.metadata.labels.unwrap()["keep"], "me");

    let fixed = configmap::read(&conn.client, namespace, "fixed").await.unwrap();
    assert!(fixed.immutable);
    let refused = configmap::change(&pool, conn, namespace, "fixed", &fixed.version, &changes, false).await.unwrap_err();
    assert!(refused.contains("immutable"), "{refused}");
    bench.clean_up().await;

    let log: Vec<(String, String, bool, Option<String>)> =
        sqlx::query_as("SELECT target, detail, ok, error FROM audit_log WHERE action = 'edit-configmap' ORDER BY at").fetch_all(&pool).await.unwrap();
    println!("{log:#?}");
    assert_eq!(log.iter().map(|row| row.2).collect::<Vec<_>>(), [false, false, true, false], "refusals are recorded, checks are not");
    assert!(log.iter().all(|row| row.1 == "keys: app.conf, new, old (removed)"));
    assert!(!format!("{log:?}").contains("TOP-SECRET"));
}

#[tokio::test]
#[ignore]
async fn live_62_lists_helm_releases_without_their_values() {
    let Some(bench) = Bench::new("panel-objects-helm").await else { return };
    let conn = &bench.panel;
    let release = |revision: i64, status: &str, record: &str| {
        format!(
            "{{ apiVersion: v1, kind: Secret, type: helm.sh/release.v1, metadata: {{ name: sh.helm.release.v1.web.v{revision}, labels: {{ owner: helm, name: web, version: '{revision}', status: {status} }} }},
  stringData: {{ release: '{record}' }} }}"
        )
    };
    bench.apply::<Secret>(&release(9, "superseded", "not the newest, so never read")).await;
    bench.apply::<Secret>(&release(10, "deployed", &helm::tests::encode(helm::tests::RECORD))).await;
    bench.apply::<Secret>("{ apiVersion: v1, kind: Secret, metadata: { name: login }, stringData: { password: hunter2 } }").await;

    let refused = helm::list(&conn.client, None).await.unwrap_err();
    assert!(refused.contains("infra-panel-helm-reader"), "{refused}");

    bench.grant("infra-panel-helm-reader").await;
    let found = helm::list(&conn.client, Some(&bench.only())).await;
    let elsewhere = helm::list(&conn.client, Some(&["panel-objects-none".to_string()])).await;
    bench.clean_up().await;
    println!("{found:#?}");

    let found = found.unwrap();
    assert_eq!(found.len(), 1);
    let web = &found[0];
    assert_eq!((web.name.as_str(), web.revision, web.state.as_str()), ("web", 10, "deployed"));
    assert_eq!((web.chart.as_deref(), web.chart_version.as_deref(), web.app_version.as_deref()), (Some("nginx"), Some("1.2.3"), Some("1.29")));
    assert_eq!((web.updated.as_deref(), web.problem.as_deref()), (Some("2026-01-02T03:04:05Z"), None));
    assert!(!serde_json::to_string(&found).unwrap().contains("hunter2"));
    assert!(elsewhere.unwrap().is_empty());
}
