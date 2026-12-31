//! Real Argo CD and real Flux in a throwaway cluster, set up with `gitops.yaml` next to this file:
//!
//!   PANEL_TEST_KUBECONFIG         an admin, who grants the optional role
//!   PANEL_TEST_PANEL_KUBECONFIG   the panel's own service account, which does everything else

use super::fate::{Change, Fate};
use super::guard::{self, Guard};
use super::owner::{Kind, Tool};
use super::{act, list, State, Synced};
use crate::cluster::model::Cluster;
use crate::cluster::service::connect_once;
use crate::k8s::actions;
use crate::live_tests;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::rbac::v1::ClusterRoleBinding;
use kube::api::{DeleteParams, Patch, PatchParams};
use kube::{Api, Client};
use serde_json::json;
use std::time::Duration;

const ROLE: &str = "infra-panel-gitops";
/// Argo CD waits up to 5 minutes when it had to correct the same Application many times.
const CORRECTED_WITHIN: u64 = 330;

async fn panel() -> Client {
    let path = std::env::var("PANEL_TEST_PANEL_KUBECONFIG").expect("PANEL_TEST_PANEL_KUBECONFIG");
    let cluster = Cluster { kubeconfig_path: Some(path), context: None, ..live_tests::cluster() };
    connect_once(&live_tests::pool().await, cluster).await.unwrap().client.clone()
}

async fn grant(yes: bool) {
    let roles = Api::<ClusterRoleBinding>::all(live_tests::conn().await.client.clone());
    if !yes {
        let _ = roles.delete(ROLE, &DeleteParams::default()).await;
        return;
    }
    let binding = json!({ "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRoleBinding", "metadata": { "name": ROLE },
        "roleRef": { "apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": ROLE },
        "subjects": [{ "kind": "ServiceAccount", "name": "infra-panel", "namespace": "infra-panel" }] });
    roles.patch(ROLE, &PatchParams::apply("panel-test").force(), &Patch::Apply(&binding)).await.unwrap();
}

async fn copies(client: &Client, namespace: &str, name: &str) -> i32 {
    Api::<Deployment>::namespaced(client.clone(), namespace).get(name).await.unwrap().spec.replicas.unwrap()
}

/// Whether the number of copies becomes `wanted` in this time.
async fn becomes(client: &Client, (namespace, name): (&str, &str), wanted: i32, seconds: u64) -> bool {
    for _ in 0..seconds {
        if copies(client, namespace, name).await == wanted {
            return true;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    false
}

async fn state(client: &Client, kind: Kind, namespace: &str, name: &str) -> Synced {
    act::find(client, None, kind, namespace, name).await.unwrap().state
}

async fn until(client: &Client, (kind, namespace, name): (Kind, &str, &str), done: impl Fn(&Synced) -> bool) -> Synced {
    for _ in 0..60 {
        let now = state(client, kind, namespace, name).await;
        if done(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("{:?}", state(client, kind, namespace, name).await);
}

async fn guarded(client: &Client, namespace: &str, name: &str) -> Guard {
    guard::object(client, "Deployment", namespace, name).await.unwrap()
}

#[tokio::test]
#[ignore = "needs a throwaway cluster with Argo CD and Flux"]
async fn live_116_lists_what_both_tools_manage() {
    let client = panel().await;
    let all = list::overview(&client, None).await.unwrap();
    assert_eq!((all.tools.as_slice(), all.problems.as_slice()), ([Tool::Argo, Tool::Flux].as_slice(), [].as_slice()));
    let of = |kind: Kind, name: &str| all.items.iter().find(|one| one.kind == kind && one.name == name).unwrap();
    let heal = of(Kind::Application, "heal");
    assert_eq!((heal.state, heal.revision.as_ref().map(String::len), heal.namespaces.as_slice()), (State::Fine, Some(40), ["lab-heal".to_string()].as_slice()));
    let app = of(Kind::Kustomization, "app");
    assert_eq!((app.state, app.sources[0].wanted.as_deref()), (State::Fine, Some("main")));
    assert_eq!(of(Kind::HelmRelease, "loose").revision.as_deref(), Some("1.0.0"));
    for (kind, said) in [(Kind::Application, "app path does not exist"), (Kind::Kustomization, "kustomization path not found")] {
        let bad = of(kind, "bad");
        assert_eq!(bad.state, State::Bad);
        assert!(bad.error.as_ref().unwrap().contains(said), "{bad:?}");
    }
    assert_eq!(of(Kind::Kustomization, "waits").state, State::Waiting);
    assert!(of(Kind::Kustomization, "nosource").sources[0].problem.as_ref().unwrap().contains("repository not found"));

    let project = list::overview(&client, Some(&["lab-heal".to_string()])).await.unwrap();
    assert!(project.items.iter().all(|one| one.namespaces == ["lab-heal"]) && !project.items.is_empty());
}

#[tokio::test]
#[ignore = "needs a throwaway cluster with Argo CD and Flux"]
async fn live_117_a_warning_says_what_really_happens() {
    let client = panel().await;
    assert_eq!(guarded(&client, "lab-hand", "own").await, Guard::default(), "nobody manages it");
    let cases = [
        ("lab-heal", "web", Fate::Undone),
        ("lab-heal", "free", Fate::Kept),
        ("lab-hand", "web", Fate::Later),
        ("lab-flux", "web", Fate::Undone),
        ("lab-flux", "free", Fate::Kept),
        ("lab-flux", "drift-web", Fate::Undone),
        ("lab-flux", "loose-web", Fate::Later),
    ];
    // What an earlier run changed: the tools then no longer say that a field is theirs.
    for (namespace, name, _) in cases {
        actions::scale(&client, "Deployment", namespace, name, 1).await.unwrap();
    }
    for (namespace, name, fate) in cases {
        let guard = guarded(&client, namespace, name).await;
        let told = guard.answers[&Change::Scale].fate;
        assert!(told == fate || told == Fate::Maybe, "{namespace}/{name}: {guard:?}");
        assert_eq!(guard.answers[&Change::Restart].fate, Fate::Kept);
        actions::restart(&client, "Deployment", namespace, name).await.unwrap();
        actions::scale(&client, "Deployment", namespace, name, 2).await.unwrap();
    }
    for (namespace, name, fate) in cases {
        let undone = becomes(&client, (namespace, name), 1, if fate == Fate::Undone { CORRECTED_WITHIN } else { 1 }).await;
        assert_eq!(undone, fate == Fate::Undone, "{namespace}/{name}");
        let template = Api::<Deployment>::namespaced(client.clone(), namespace).get(name).await.unwrap().spec.template;
        assert!(template.metadata.unwrap().annotations.unwrap().contains_key("kubectl.kubernetes.io/restartedAt"), "the restart of {namespace}/{name} stays");
        if fate == Fate::Undone {
            assert_eq!(guarded(&client, namespace, name).await.answers[&Change::Scale].fate, Fate::Undone, "{namespace}/{name}: the field is git's again");
        }
    }
}

#[tokio::test]
#[ignore = "needs a throwaway cluster with Argo CD and Flux"]
async fn live_118_sync_pause_and_resume() {
    let client = panel().await;
    let (heal, hand, app, loose) = ((Kind::Application, "argocd", "heal"), (Kind::Application, "argocd", "hand"), (Kind::Kustomization, "lab-flux", "app"), (Kind::HelmRelease, "lab-flux", "loose"));
    let pause = |one, yes| act::pause(&client, None, one, yes);
    let sync = |(kind, namespace, name): (Kind, &'static str, &'static str)| act::sync(&client, None, kind, namespace, name);

    grant(false).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    for said in [pause(heal, true).await.unwrap_err(), sync(app).await.unwrap_err(), sync(hand).await.unwrap_err()] {
        assert!(said.contains("infra-panel-gitops"), "{said}");
    }
    grant(true).await;
    tokio::time::sleep(Duration::from_secs(2)).await;

    // Argo CD without automatic sync: what was changed by hand goes with a sync.
    actions::scale(&client, "Deployment", "lab-hand", "web", 3).await.unwrap();
    until(&client, hand, |one| one.state == State::Differs).await;
    sync(hand).await.unwrap();
    until(&client, hand, |one| one.state == State::Fine).await;
    assert_eq!(copies(&client, "lab-hand", "web").await, 1);
    assert!(pause(hand, true).await.unwrap_err().contains("nothing to pause"));

    pause(heal, true).await.unwrap();
    assert!(state(&client, heal.0, heal.1, heal.2).await.paused);
    assert_eq!(guarded(&client, "lab-heal", "web").await.answers[&Change::Scale].fate, Fate::Later);
    actions::scale(&client, "Deployment", "lab-heal", "web", 3).await.unwrap();
    assert!(!becomes(&client, ("lab-heal", "web"), 1, 20).await, "it is paused");
    pause(heal, false).await.unwrap();
    assert!(becomes(&client, ("lab-heal", "web"), 1, CORRECTED_WITHIN).await, "it corrects again");

    pause(app, true).await.unwrap();
    assert!(sync(app).await.unwrap_err().contains("Resume it first"));
    actions::scale(&client, "Deployment", "lab-flux", "web", 3).await.unwrap();
    assert!(!becomes(&client, ("lab-flux", "web"), 1, 70).await, "it is paused");
    pause(app, false).await.unwrap();
    assert!(becomes(&client, ("lab-flux", "web"), 1, 60).await, "it corrects again");

    for one in [app, loose] {
        sync(one).await.unwrap();
        until(&client, one, |now| now.state == State::Fine).await;
    }
    let said = act::pause(&client, Some(&["lab-hand".to_string()]), heal, true).await.unwrap_err();
    assert!(said.contains("does not belong"), "{said}");
    grant(false).await;
}

#[tokio::test]
#[ignore = "needs a throwaway cluster with Argo CD and Flux"]
async fn live_119_a_package_says_who_installs_it() {
    let client = live_tests::conn().await.client.clone();
    let flux = guard::package(&client, "lab-flux", "drift").await.unwrap();
    assert_eq!((flux.by.as_deref(), flux.answers[&Change::Update].fate), (Some("HelmRelease lab-flux/drift"), Fate::Undone));
    let argo = guard::package(&client, "lab-heal", "packed").await.unwrap();
    assert_eq!((argo.by.as_deref(), argo.answers[&Change::Remove].fate), (Some("Application argocd/packed"), Fate::Undone));
    assert_eq!(guard::package(&client, "flux-system", "flux2").await.unwrap(), Guard::default());
    let names = [("lab-flux", "loose"), ("lab-heal", "packed"), ("argocd", "argo-cd")].map(|(namespace, name)| (namespace.to_string(), name.to_string()));
    let found: Vec<_> = guard::packages(&client, &names).await.unwrap().into_iter().map(|one| (one.name, one.tool)).collect();
    assert_eq!(found, [("loose".to_string(), Tool::Flux), ("packed".to_string(), Tool::Argo)]);
}
