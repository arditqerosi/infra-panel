//! Helm packages against a real cluster, made by the real program:
//!
//!   PANEL_TEST_KUBECONFIG   the throwaway cluster
//!   PANEL_TEST_HELM         the `helm` program

use crate::charts::fetch;
use crate::k8s::helm;
use crate::live_tests;
use k8s_openapi::api::core::v1::ConfigMap;
use kube::api::{Patch, PatchParams};
use kube::Api;
use serde_json::json;
use std::path::Path;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;

const NAMESPACE: &str = "panel-test-helm";

fn program() -> Option<(String, String)> {
    let found = std::env::var("PANEL_TEST_HELM").ok().zip(std::env::var("PANEL_TEST_KUBECONFIG").ok());
    if found.is_none() {
        println!("SKIPPED: set PANEL_TEST_HELM and PANEL_TEST_KUBECONFIG");
    }
    found
}

/// Runs `helm` as somebody in a terminal would.
async fn helm(program: &(String, String), arguments: &[&str], settings: &str) -> bool {
    let mut child = tokio::process::Command::new(&program.0)
        .args(arguments)
        .args(["--namespace", NAMESPACE])
        .env("KUBECONFIG", &program.1)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(settings.as_bytes()).await.unwrap();
    child.wait().await.unwrap().success()
}

/// A chart with one ConfigMap.
fn chart(folder: &Path, version: &str) -> String {
    std::fs::create_dir_all(folder.join("templates")).unwrap();
    std::fs::write(folder.join("Chart.yaml"), format!("apiVersion: v2\nname: proof\nversion: {version}\nappVersion: '7'\ndescription: Only for a test\n")).unwrap();
    std::fs::write(folder.join("values.yaml"), "note: default\n").unwrap();
    std::fs::write(folder.join("templates/all.yaml"), "apiVersion: v1\nkind: ConfigMap\nmetadata: { name: {{ .Release.Name }}-notes }\ndata: { note: {{ .Values.note | quote }} }\n").unwrap();
    folder.to_string_lossy().to_string()
}

#[tokio::test]
#[ignore]
async fn live_100_reads_a_package_that_helm_made() {
    let Some(program) = program() else { return };
    let folder = std::env::temp_dir().join(format!("panel-chart-{}", uuid::Uuid::new_v4()));
    let chart = chart(&folder, "1.2.3");
    helm(&program, &["uninstall", "web", "--ignore-not-found"], "").await;
    assert!(helm(&program, &["install", "web", &chart, "--create-namespace", "--description", "The first", "--values", "-"], "note: mine\nadminPassword: hunter2\n").await);
    assert!(helm(&program, &["upgrade", "web", &chart, "--reuse-values", "--description", "Two copies", "--values", "-"], "url: postgres://me:hunter2@db\n").await);

    let conn = live_tests::conn().await;
    let api = Api::<ConfigMap>::namespaced(conn.client.clone(), NAMESPACE);
    let note = json!({ "apiVersion": "v1", "kind": "ConfigMap", "metadata": { "name": "infra-panel-helm" }, "data": { "web": r#"{"source":"https://charts.example.com","chart":"proof"}"# } });
    api.patch("infra-panel-helm", &PatchParams::apply("panel-test").force(), &Patch::Apply(&note)).await.unwrap();

    let only = [NAMESPACE.to_string()];
    let listed = helm::list(&conn.client, Some(&only)).await.unwrap();
    let details = helm::details(&conn.client, Some(&only), NAMESPACE, "web").await.unwrap();
    let elsewhere = helm::details(&conn.client, Some(&["other".to_string()]), NAMESPACE, "web").await;
    let gone = helm::details(&conn.client, None, NAMESPACE, "never-there").await;
    helm(&program, &["uninstall", "web"], "").await;
    std::fs::remove_dir_all(&folder).unwrap();
    println!("{details:#?}");

    assert_eq!(listed.iter().map(|one| (one.name.as_str(), one.revision)).collect::<Vec<_>>(), [("web", 2)]);
    let versions: Vec<_> = details.versions.iter().map(|one| (one.revision, one.state.as_str(), one.description.as_deref().unwrap())).collect();
    assert_eq!(versions, [(2, "deployed", "Two copies"), (1, "superseded", "The first")]);
    assert_eq!(details.versions[0].about.as_deref(), Some("Only for a test"));
    assert_eq!(details.settings.as_deref(), Some("adminPassword: (hidden)\nnote: mine\nurl: (hidden)\n"));
    assert_eq!((details.hidden, details.source.unwrap().chart.as_str()), (2, "proof"));
    assert!(elsewhere.is_err() && gone.unwrap_err().contains("no longer installed"));
}

/// Asks real chart sources on the internet. Nothing is sent but the question.
#[tokio::test]
#[ignore]
async fn live_101_finds_charts_in_repositories_and_registries() {
    let sources = [
        ("https://charts.jetstack.io", "cert-manager"),
        ("https://prometheus-community.github.io/helm-charts", "kube-prometheus-stack"),
        ("oci://quay.io/jetstack/charts/cert-manager", "cert-manager"),
        ("oci://ghcr.io/prometheus-community/charts/prometheus", "prometheus"),
    ];
    for (address, name) in sources {
        let started = std::time::Instant::now();
        let charts = fetch::look_up(address, None).await.unwrap_or_else(|e| panic!("{address}: {e}"));
        let chart = charts.iter().find(|chart| chart.name == name).unwrap();
        let newest = &chart.versions[0];
        let file = fetch::download(address, None, newest).await.unwrap_or_else(|e| panic!("{address}: {e}"));
        println!("{address}: {} charts, {name} {}, {:?}, {} KB, {:?}", charts.len(), newest.version, newest.created, file.len() / 1024, started.elapsed());
        assert!(file.starts_with(&[0x1f, 0x8b]));
    }
    for address in ["oci://ghcr.io/helm/no-such-chart-here", "https://example.com"] {
        println!("{address}: {}", fetch::look_up(address, None).await.unwrap_err());
    }
}
