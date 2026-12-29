use super::*;
use serde_json::{json, Value};

fn namespace(change: impl FnOnce(&mut Value)) -> Namespace {
    let mut value = json!({
        "metadata": {
            "name": "shop-pr-login", "uid": "1", "creationTimestamp": "2026-12-29T10:00:00Z",
            "labels": { PREVIEW: "true", OF: "shop" },
            "annotations": { NAME: "login", BRANCH: "login-fix", VERSION: "abc", HOST: "login.preview.example.com", UNTIL: "2027-01-05T10:00:00+00:00" },
        },
    });
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

fn pod(phase: &str, prepare: Value, step: Value) -> Pod {
    serde_json::from_value(json!({
        "metadata": { "name": STEPS, "annotations": { "infra-panel/steps": "[\"Deploy\"]" } },
        "spec": { "initContainers": [{ "name": "prepare" }], "containers": [{ "name": "step-0" }] },
        "status": { "phase": phase, "initContainerStatuses": [status("prepare", prepare)], "containerStatuses": [status("step-0", step)] },
    }))
    .unwrap()
}

fn status(name: &str, state: Value) -> Value {
    json!({ "name": name, "image": "", "imageID": "", "ready": false, "restartCount": 0, "state": state })
}

fn ended_with(code: i32) -> Value {
    json!({ "terminated": { "exitCode": code, "startedAt": "2026-12-29T10:00:01Z", "finishedAt": "2026-12-29T10:00:03Z" } })
}

fn seen(namespace: &Namespace, pod: Option<&Pod>) -> (String, Option<String>) {
    let copy = of(namespace, pod, None).unwrap();
    (copy.state, copy.problem)
}

#[test]
fn only_a_labelled_namespace_is_a_copy() {
    assert!(of(&namespace(|_| {}), None, None).is_some());
    assert!(of(&namespace(|n| n["metadata"]["labels"] = json!({})), None, None).is_none());
    assert!(of(&namespace(|n| n["metadata"]["labels"][PREVIEW] = json!("false")), None, None).is_none());
}

#[test]
fn says_how_far_a_copy_is() {
    let plain = namespace(|_| {});
    let waits = json!({ "waiting": { "reason": "PodInitializing" } });
    assert_eq!(seen(&plain, None), ("starting".into(), None));
    let runs = pod("Pending", json!({ "running": { "startedAt": "2026-12-29T10:00:01Z" } }), waits.clone());
    assert_eq!(seen(&plain, Some(&runs)), ("running".into(), None));
    assert_eq!(steps(&runs).iter().map(|s| s.status.as_str()).collect::<Vec<_>>(), ["running", "pending"]);
    let done = pod("Succeeded", ended_with(0), ended_with(0));
    assert_eq!(seen(&plain, Some(&done)), ("ready".into(), None));
    let failed = pod("Failed", ended_with(0), ended_with(1));
    assert_eq!(seen(&plain, Some(&failed)), ("failed".into(), Some("The step Deploy failed".into())));
    let early = pod("Failed", ended_with(1), waits);
    assert_eq!(steps(&early).iter().map(|s| s.status.as_str()).collect::<Vec<_>>(), ["failed", "skipped"]);
    let no_image = pod("Pending", json!({ "waiting": { "reason": "ErrImagePull", "message": "not found" } }), json!({ "waiting": { "reason": "PodInitializing" } }));
    assert_eq!(seen(&plain, Some(&no_image)), ("running".into(), Some("ErrImagePull: not found".into())));
}

#[test]
fn a_problem_of_the_app_is_told_too() {
    let told = namespace(|n| n["metadata"]["annotations"][PROBLEM] = json!("The files could not be sent"));
    assert_eq!(seen(&told, None), ("failed".into(), Some("The files could not be sent".into())));
}

#[test]
fn names_what_keeps_it_from_going() {
    let hangs = namespace(|n| {
        n["metadata"]["deletionTimestamp"] = json!("2026-12-29T11:00:00Z");
        n["status"] = json!({ "conditions": [
            { "type": "NamespaceDeletionContentFailure", "status": "False", "message": "All content successfully deleted" },
            { "type": "NamespaceFinalizersRemaining", "status": "True", "message": "Some content has finalizers remaining: example.com/x in 1 resource instances" },
        ] });
    });
    let (state, problem) = seen(&hangs, None);
    assert_eq!(state, "removing");
    assert!(problem.unwrap().starts_with("Some content has finalizers"));
}

#[test]
fn never_ends_a_copy_whose_date_cannot_be_read() {
    let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc);
    let copy = |until: Option<&str>| of(&namespace(|n| n["metadata"]["annotations"][UNTIL] = json!(until.unwrap_or(""))), None, None).unwrap();
    assert_eq!(ended(&copy(Some("2027-01-05T10:00:00+00:00")), at("2027-01-05T10:00:01Z")), Some(true));
    assert_eq!(ended(&copy(Some("2027-01-05T10:00:00+00:00")), at("2027-01-05T09:59:59Z")), Some(false));
    assert_eq!(ended(&copy(Some("tomorrow")), at("2030-01-01T00:00:00Z")), None);
    assert_eq!(ended(&copy(None), at("2030-01-01T00:00:00Z")), None);
}

#[test]
fn stays_ready_when_the_server_with_its_steps_is_gone() {
    let done = |version: &str| namespace(|n| n["metadata"]["annotations"][DONE] = json!(version));
    assert_eq!(seen(&done("abc"), None).0, "ready");
    assert_eq!(seen(&done("older"), None).0, "starting");
}
