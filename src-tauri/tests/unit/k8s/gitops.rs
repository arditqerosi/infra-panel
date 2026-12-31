use super::act::operation;
use super::fate::{decide, in_git, Case, Change, Fate, Ignored, Stance};
use super::guard::{choose, judge, shared};
use super::list::reaches;
use super::owner::{owner, tool, Kind, ARGO_MANAGER};
use super::*;
use kube::api::DynamicObject;
use serde_json::json;

fn object(value: Value) -> DynamicObject {
    serde_json::from_value(value).unwrap()
}

/// A Deployment `web` in `shop`, as Argo CD applies it the usual way.
fn by_argo(id: &str, spec: Value) -> DynamicObject {
    let sent = json!({ "metadata": { "annotations": { "argocd.argoproj.io/tracking-id": id } }, "spec": spec }).to_string();
    object(json!({ "metadata": { "name": "web", "namespace": "shop", "annotations": {
        "argocd.argoproj.io/tracking-id": id,
        "kubectl.kubernetes.io/last-applied-configuration": sent,
    } }, "spec": spec }))
}

fn by_flux(fields: Value, more: Value) -> DynamicObject {
    let mut one = json!({ "metadata": { "name": "web", "namespace": "shop",
        "labels": { "kustomize.toolkit.fluxcd.io/name": "apps", "kustomize.toolkit.fluxcd.io/namespace": "flux-system" },
        "managedFields": [{ "manager": "kustomize-controller", "operation": "Apply", "fieldsV1": fields }] } });
    one["metadata"]["annotations"] = more;
    object(one)
}

fn target() -> Target {
    Target { group: "apps".into(), kind: "Deployment".into(), namespace: "shop".into(), name: "web".into() }
}

const ID: &str = "shop:apps/Deployment:shop/web";

fn app(spec: Value) -> DynamicObject {
    let mut all = json!({ "destination": { "server": "https://kubernetes.default.svc", "namespace": "shop" } });
    all.as_object_mut().unwrap().extend(spec.as_object().unwrap().clone());
    object(json!({ "metadata": { "name": "shop", "namespace": "argocd" }, "spec": all, "status": {
        "sync": { "status": "Synced" }, "health": { "status": "Healthy" },
        "resources": [{ "group": "apps", "kind": "Deployment", "namespace": "shop", "name": "web" }],
    } }))
}

fn healing(more: Value) -> DynamicObject {
    let mut spec = json!({ "syncPolicy": { "automated": { "selfHeal": true } } });
    spec.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    app(spec)
}

fn kustomization(spec: Value) -> DynamicObject {
    let mut all = json!({ "interval": "10m0s", "path": "./apps" });
    all.as_object_mut().unwrap().extend(spec.as_object().unwrap().clone());
    object(json!({ "metadata": { "name": "apps", "namespace": "flux-system" }, "spec": all, "status": {
        "inventory": { "entries": [{ "id": "shop_web_apps_Deployment", "v": "v1" }] },
    } }))
}

fn fate(change: Change, web: &DynamicObject, by: &DynamicObject) -> Fate {
    judge(change, web, &target(), &owner("Deployment", &web.metadata).unwrap(), by).fate
}

#[test]
fn an_object_names_its_owner() {
    let of = |metadata: Value| owner("Deployment", &object(json!({ "metadata": metadata })).metadata).map(|owner| owner.title());
    let tracked = |id: &str| of(json!({ "name": "web", "namespace": "shop", "annotations": { "argocd.argoproj.io/tracking-id": id } }));
    assert_eq!(tracked(ID).as_deref(), Some("Application shop"));
    assert_eq!(tracked("team_shop:apps/Deployment:shop/web").as_deref(), Some("Application team/shop"));
    // An operator copied the annotation to an object of its own.
    assert_eq!(tracked("shop:apps/Deployment:shop/other"), None);
    assert_eq!(tracked("shop:example.com/Database:shop/web"), None);
    assert_eq!(tracked("nonsense"), None);
    assert_eq!(of(json!({ "labels": { "argocd.argoproj.io/instance": "shop" } })).as_deref(), Some("Application shop"));
    assert_eq!(of(json!({ "labels": { "helm.toolkit.fluxcd.io/name": "db", "helm.toolkit.fluxcd.io/namespace": "data" } })).as_deref(), Some("HelmRelease data/db"));
    assert_eq!(of(json!({ "labels": { "argocd.argoproj.io/instance": "team_shop" } })).as_deref(), Some("Application team/shop"));
    // Many charts set this label without any of the tools.
    assert_eq!(of(json!({ "labels": { "app.kubernetes.io/instance": "shop" } })), None);
    assert_eq!(of(json!({ "labels": { "app.kubernetes.io/instance": "shop" }, "managedFields": [{ "manager": ARGO_MANAGER }] })).as_deref(), Some("Application shop"));
    assert_eq!(tool("Deployment", &object(json!({ "metadata": { "name": "free" } })).metadata), None);
}

#[test]
fn argo_undoes_only_with_self_heal() {
    let web = by_argo(ID, json!({ "replicas": 1, "template": {} }));
    let scale = |by: &DynamicObject| fate(Change::Scale, &web, by);
    assert_eq!(scale(&healing(json!({}))), Fate::Undone);
    assert_eq!(fate(Change::GoBack, &web, &healing(json!({}))), Fate::Undone);
    assert_eq!(fate(Change::Restart, &web, &healing(json!({}))), Fate::Kept);
    assert_eq!(scale(&app(json!({}))), Fate::Later, "by hand");
    assert_eq!(scale(&app(json!({ "syncPolicy": { "automated": {} } }))), Fate::Later, "no self-heal");
    assert_eq!(scale(&app(json!({ "syncPolicy": { "automated": { "selfHeal": true, "enabled": false } } }))), Fate::Later, "paused");
    let mut skipped = healing(json!({}));
    skipped.metadata.annotations = Some([("argocd.argoproj.io/skip-reconcile".to_string(), "true".to_string())].into());
    assert_eq!(scale(&skipped), Fate::Later);
}

#[test]
fn a_field_that_git_does_not_set_stays() {
    let web = by_argo(ID, json!({ "template": {} }));
    assert_eq!(fate(Change::Scale, &web, &healing(json!({}))), Fate::Kept);
    let web = by_flux(json!({ "f:spec": { "f:template": {} } }), json!({}));
    assert_eq!(fate(Change::Scale, &web, &kustomization(json!({}))), Fate::Kept);
    assert_eq!(fate(Change::GoBack, &web, &kustomization(json!({}))), Fate::Undone);
}

#[test]
fn a_field_that_somebody_took_over_is_not_known() {
    let mut web = by_flux(json!({ "f:spec": {} }), json!({}));
    let other = json!({ "manager": "unknown", "operation": "Update", "fieldsV1": { "f:spec": { "f:replicas": {} } } });
    web.metadata.managed_fields.as_mut().unwrap().push(serde_json::from_value(other).unwrap());
    assert_eq!(in_git(&web, "kustomize-controller", Change::Scale), None);
    assert_eq!(fate(Change::Scale, &web, &kustomization(json!({}))), Fate::Maybe);
    // Applied with kubectl, by hand: it says nothing about git.
    let sent = json!({ "spec": { "replicas": 2 } }).to_string();
    let web = object(json!({ "metadata": { "annotations": { "kubectl.kubernetes.io/last-applied-configuration": sent } } }));
    assert_eq!(in_git(&web, ARGO_MANAGER, Change::Scale), None);
}

#[test]
fn argo_rules_about_fields() {
    let web = by_argo(ID, json!({ "replicas": 1 }));
    let with = |rule: Value, options: Value| fate(Change::Scale, &web, &healing(json!({ "ignoreDifferences": [rule], "syncPolicy": { "automated": { "selfHeal": true }, "syncOptions": options } })));
    let rule = json!({ "group": "apps", "kind": "Deployment", "jsonPointers": ["/spec/replicas"] });
    assert_eq!(with(rule.clone(), json!([])), Fate::Later);
    assert_eq!(with(rule, json!(["RespectIgnoreDifferences=true"])), Fate::Kept);
    assert_eq!(with(json!({ "group": "*", "kind": "*", "jqPathExpressions": [".spec.replicas"] }), json!([])), Fate::Later);
    assert_eq!(with(json!({ "group": "apps", "kind": "Deployment", "jqPathExpressions": [".spec | select(.x)"] }), json!([])), Fate::Maybe);
    assert_eq!(with(json!({ "group": "apps", "kind": "Deployment", "name": "other", "jsonPointers": ["/spec/replicas"] }), json!([])), Fate::Undone);
    assert_eq!(with(json!({ "group": "apps", "kind": "StatefulSet", "jsonPointers": ["/spec/replicas"] }), json!([])), Fate::Undone);
}

#[test]
fn flux_undoes_within_its_interval() {
    let fields = json!({ "f:spec": { "f:replicas": {} } });
    let web = by_flux(fields.clone(), json!({}));
    let owner = owner("Deployment", &web.metadata).unwrap();
    let answer = judge(Change::Scale, &web, &target(), &owner, &kustomization(json!({})));
    assert_eq!((answer.fate, answer.text.contains("within 10m,")), (Fate::Undone, true), "{}", answer.text);
    assert_eq!(fate(Change::Scale, &web, &kustomization(json!({ "suspend": true }))), Fate::Later);
    let ignore = |target: Value| fate(Change::Scale, &web, &kustomization(json!({ "ignore": [{ "paths": ["/spec/replicas"], "target": target }] })));
    assert_eq!(ignore(json!({ "kind": "Deployment" })), Fate::Kept);
    assert_eq!(ignore(json!({ "kind": "Deployment", "name": "other" })), Fate::Undone);
    assert_eq!(ignore(json!({ "name": "we.*" })), Fate::Maybe);
    let left = by_flux(fields, json!({ "kustomize.toolkit.fluxcd.io/reconcile": "disabled" }));
    assert_eq!(fate(Change::Scale, &left, &kustomization(json!({}))), Fate::Kept);
}

#[test]
fn a_helm_release_corrects_only_with_drift_detection() {
    let web = object(json!({ "metadata": { "name": "web", "namespace": "shop",
        "labels": { "helm.toolkit.fluxcd.io/name": "web", "helm.toolkit.fluxcd.io/namespace": "shop" },
        "managedFields": [{ "manager": "helm-controller", "operation": "Apply", "fieldsV1": { "f:spec": { "f:replicas": {} } } }] } }));
    let release = |spec: Value| object(json!({ "metadata": { "name": "web", "namespace": "shop" }, "spec": spec }));
    assert_eq!(fate(Change::Scale, &web, &release(json!({ "interval": "5m" }))), Fate::Later);
    assert_eq!(fate(Change::Scale, &web, &release(json!({ "interval": "5m", "driftDetection": { "mode": "warn" } }))), Fate::Later);
    assert_eq!(fate(Change::Scale, &web, &release(json!({ "interval": "5m", "driftDetection": { "mode": "enabled" } }))), Fate::Undone);
}

#[test]
fn an_object_that_git_no_longer_has_is_not_known() {
    let web = by_flux(json!({ "f:spec": { "f:replicas": {} } }), json!({}));
    let mut by = kustomization(json!({}));
    by.data["status"]["inventory"]["entries"] = json!([]);
    assert_eq!(fate(Change::Scale, &web, &by), Fate::Maybe);
    let web = by_argo(ID, json!({ "replicas": 1 }));
    let mut by = healing(json!({}));
    by.data["status"]["resources"][0]["requiresPruning"] = json!(true);
    assert_eq!(fate(Change::Scale, &web, &by), Fate::Maybe);
}

#[test]
fn an_application_for_another_cluster_is_not_the_one() {
    let away = |namespace: &str| object(json!({ "metadata": { "name": "shop", "namespace": namespace }, "spec": { "destination": { "server": "https://10.0.0.9:6443" } } }));
    assert!(choose(vec![away("argocd")], Kind::Application, &target()).is_none());
    let found = choose(vec![away("team"), app(json!({}))], Kind::Application, &target()).unwrap();
    assert_eq!(found.metadata.namespace.as_deref(), Some("argocd"));
}

#[test]
fn a_package_comes_back() {
    let stance = Stance::PutsBack { when: "within 10m".into() };
    let case = Case { tool: "Flux", by: "HelmRelease shop/db", stance: &stance, ignored: Ignored::No, in_git: Some(true) };
    assert_eq!(decide(Change::Update, &case).fate, Fate::Undone);
    assert!(decide(Change::Remove, &case).text.contains("installs this package again within 10m"));
    let release = |spec: Value| flux::package(&object(json!({ "metadata": { "name": "db", "namespace": "shop" }, "spec": spec })));
    assert_eq!(release(json!({})), ("shop".into(), "db".into()));
    assert_eq!(release(json!({ "targetNamespace": "data" })), ("shop".into(), "data-db".into()));
    assert_eq!(release(json!({ "targetNamespace": "data", "storageNamespace": "data", "releaseName": "pg" })), ("data".into(), "pg".into()));
}

#[test]
fn reads_an_application() {
    let mut one = healing(json!({ "source": { "repoURL": "https://me:secret@git.example.com/shop.git", "path": "k8s", "targetRevision": "main" } }));
    let state = argo::read(&one, None);
    assert_eq!((state.state, state.words.as_str(), state.paused, state.no_pause.is_none()), (State::Fine, "Synced, Healthy", false, true));
    assert_eq!(state.sources[0].address.as_deref(), Some("https://git.example.com/shop.git"));
    assert!(!serde_json::to_string(&state).unwrap().contains("secret"));
    one.data["status"]["conditions"] = json!([{ "type": "ComparisonError", "message": "cannot read https://me:secret@git.example.com/shop.git: no access" }]);
    let state = argo::read(&one, None);
    assert_eq!(state.state, State::Bad);
    assert_eq!(state.error.as_deref(), Some("cannot read https://git.example.com/shop.git: no access"));
    one.data["status"]["operationState"] = json!({ "phase": "Running" });
    let state = argo::read(&one, None);
    assert_eq!((state.state, state.no_sync.is_some()), (State::Running, true));
    assert!(argo::read(&app(json!({})), None).no_pause.unwrap().contains("nothing to pause"));
}

#[test]
fn reads_a_kustomization() {
    let ready = |status: &str, reason: &str| json!([{ "type": "Ready", "status": status, "reason": reason, "message": "because" }]);
    let mut one = kustomization(json!({ "sourceRef": { "kind": "GitRepository", "name": "shop" } }));
    let source = object(json!({ "metadata": { "name": "shop", "namespace": "flux-system" }, "spec": { "url": "ssh://git@git.example.com/shop", "ref": { "tag": "v1" } },
        "status": { "conditions": ready("False", "GitOperationFailed") } }));
    one.data["status"]["conditions"] = ready("False", "DependencyNotReady");
    let sources = [("GitRepository".to_string(), source)];
    let state = flux::read(&one, Kind::Kustomization, &sources, None);
    assert_eq!((state.state, state.sources[0].address.as_deref(), state.sources[0].wanted.as_deref()), (State::Waiting, Some("ssh://git.example.com/shop"), Some("v1")));
    assert_eq!(state.sources[0].problem.as_deref(), Some("because"));
    one.data["status"]["conditions"] = ready("False", "BuildFailed");
    assert_eq!(flux::read(&one, Kind::Kustomization, &sources, None).state, State::Bad);
    one.data["status"]["conditions"] = ready("True", "ReconciliationSucceeded");
    assert_eq!(flux::read(&one, Kind::Kustomization, &sources, None).state, State::Fine);
}

#[test]
fn a_project_sees_its_own_and_acts_only_inside() {
    let (own, other) = (vec!["shop".to_string()], vec!["blog".to_string()]);
    let mut one = kustomization(json!({}));
    let state = |one: &DynamicObject, shown: &[String]| flux::read(one, Kind::Kustomization, &[], Some(shown));
    assert!(reaches(&state(&one, &own), Some(&own)) && state(&one, &own).outside.is_empty());
    assert!(!reaches(&state(&one, &other), Some(&other)));
    one.data["status"]["inventory"]["entries"] = json!([{ "id": "shop_web_apps_Deployment" }, { "id": "blog_web_apps_Deployment" }, { "id": "_shop__Namespace" }, { "id": "_admin_rbac.authorization.k8s.io_ClusterRole" }]);
    assert_eq!(state(&one, &own).outside, ["ClusterRole admin", "namespace blog"]);
    let shop = argo::read(&app(json!({})), Some(&own));
    assert!(reaches(&shop, Some(&own)) && shop.outside.is_empty());
    let away = argo::read(&app(json!({ "destination": { "name": "far", "namespace": "shop" } })), Some(&own));
    assert!(!reaches(&away, Some(&own)), "the same namespace of another cluster");
}

#[test]
fn a_sync_takes_the_options_of_the_application() {
    let plain = operation(&app(json!({})));
    assert_eq!((&plain["sync"]["prune"], plain["sync"].get("syncOptions")), (&json!(false), None));
    let full = operation(&app(json!({ "syncPolicy": { "automated": { "prune": true }, "syncOptions": ["CreateNamespace=true"], "retry": { "limit": 2 } } })));
    assert_eq!((&full["sync"]["prune"], &full["sync"]["syncOptions"], &full["retry"]["limit"]), (&json!(true), &json!(["CreateNamespace=true"]), &json!(2)));
}

#[test]
fn a_message_keeps_no_password() {
    let said = "rpc error: `helm template . --name-template shop --set db.password=hunter2 --include-crds` failed exit status 1: Error: chart";
    assert_eq!(message(said), "rpc error: `helm template . …` failed exit status 1: Error: chart");
    assert_eq!(message("ran helm --set-string a=hunter2"), "ran helm …");
    assert_eq!(message("get \"https://me:hunter2@a.example.com/x?token=hunter2\": no, https://b.example.com?key=hunter2"), "get \"https://a.example.com/x\": no, https://b.example.com");
    assert_eq!(message("`selector` does not match"), "`selector` does not match");
}

#[test]
fn a_rule_about_a_part_is_not_an_answer() {
    let web = by_argo(ID, json!({ "replicas": 1, "template": {} }));
    let with = |path: &str| healing(json!({ "ignoreDifferences": [{ "group": "apps", "kind": "Deployment", "jsonPointers": [path] }] }));
    assert_eq!(fate(Change::GoBack, &web, &with("/spec/template/spec/containers/0/image")), Fate::Maybe);
    assert_eq!(fate(Change::Edit, &web, &with("/spec/replicas")), Fate::Maybe);
    assert_eq!(fate(Change::GoBack, &web, &with("/spec/replicas")), Fate::Undone);
    let web = by_flux(json!({ "f:spec": { "f:template": {} } }), json!({}));
    let by = kustomization(json!({ "ignore": [{ "paths": ["/spec/template/spec"] }] }));
    assert_eq!(fate(Change::GoBack, &web, &by), Fate::Maybe);
}

#[test]
fn the_switch_of_keda_stays_unless_git_has_it() {
    let one = |annotations: Value| {
        let mut one = json!({ "metadata": { "name": "web", "namespace": "shop", "labels": { "kustomize.toolkit.fluxcd.io/name": "apps" } } });
        one["metadata"]["managedFields"] = json!([{ "manager": "kustomize-controller", "operation": "Apply", "fieldsV1": { "f:metadata": { "f:annotations": annotations } } }]);
        object(one)
    };
    assert_eq!(fate(Change::Switch, &one(json!({})), &kustomization(json!({}))), Fate::Kept);
    assert_eq!(fate(Change::Switch, &one(json!({ "f:autoscaling.keda.sh/paused-replicas": {} })), &kustomization(json!({}))), Fate::Undone);
}

#[test]
fn counts_what_a_package_shares() {
    let of = |kind: &str, name: &str| (if kind == "Deployment" { "apps" } else { "" }.to_string(), kind.to_string(), "shop".to_string(), name.to_string());
    let contents = [of("Deployment", "web"), of("Namespace", "shop"), of("ConfigMap", "web")];
    let space = Target { group: String::new(), kind: "Namespace".into(), namespace: String::new(), name: "shop".into() };
    assert_eq!((shared(&contents, &[target(), space.clone()]), shared(&contents, &[space]), shared(&contents, &[])), (2, 1, 0));
}

#[test]
fn a_project_cannot_start_what_is_not_known() {
    let mut new = app(json!({}));
    new.data["status"] = json!({});
    assert!(!argo::read(&new, Some(&["shop".to_string()])).outside.is_empty());
    assert!(argo::read(&new, None).outside.is_empty());
}
