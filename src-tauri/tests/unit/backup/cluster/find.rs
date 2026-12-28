use super::*;
use serde_json::json;

fn pod(value: serde_json::Value) -> Pod {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_pod_is_named_after_what_made_it() {
    let owned = |kind: &str, owner: &str, hash: Option<&str>| {
        workload(&pod(json!({ "metadata": { "name": "x-1", "labels": hash.map(|h| json!({ "pod-template-hash": h })),
            "ownerReferences": [{ "apiVersion": "v1", "kind": kind, "name": owner, "uid": "u" }] } })))
    };
    assert_eq!(owned("ReplicaSet", "shop-db-5c9", Some("5c9")), "shop-db");
    assert_eq!(owned("StatefulSet", "pg", None), "pg");
    assert_eq!(workload(&pod(json!({ "metadata": { "name": "alone" } }))), "alone");
}

#[test]
fn a_volume_that_nothing_speaks_for_is_named() {
    let files = pod(json!({ "metadata": {}, "spec": {
        "volumes": [{ "name": "data", "persistentVolumeClaim": { "claimName": "files" } }, { "name": "logs", "hostPath": { "path": "/var/log" } }, { "name": "tmp", "emptyDir": {} }],
        "containers": [{ "name": "main", "volumeMounts": [{ "name": "data", "mountPath": "/a" }, { "name": "logs", "mountPath": "/b" }, { "name": "tmp", "mountPath": "/c" }] }] } }));
    assert_eq!(claims(&files, &files.spec.as_ref().unwrap().containers[0]).collect::<Vec<_>>(), ["files"]);

    let source = |workload: &str, container: &str| (format!("shop.{workload}"), container.to_string());
    let claim = |name: &str| ("shop".to_string(), name.to_string());
    let mounts = BTreeMap::from([
        (claim("files"), BTreeSet::from([source("store", "main")])),
        (claim("pg"), BTreeSet::from([source("db", "exporter"), source("db", "postgres")])),
    ]);
    let told = BTreeSet::from([source("db", "postgres")]);
    assert_eq!(left_out(&mounts, &told), ["shop.store: volume files has no database or file store that this app knows"]);
}

#[test]
fn a_workload_that_is_down_is_named() {
    let one = |name: &str, namespace: &str, claim: bool, phase: &str, ready: bool| {
        let volume = if claim { json!({ "name": "data", "persistentVolumeClaim": { "claimName": name } }) } else { json!({ "name": "data", "emptyDir": {} }) };
        pod(json!({ "metadata": { "name": format!("{name}-{ready}"), "namespace": namespace, "ownerReferences": [{ "apiVersion": "v1", "kind": "StatefulSet", "name": name, "uid": "u" }] },
            "spec": { "volumes": [volume], "containers": [{ "name": "main", "volumeMounts": [{ "name": "data", "mountPath": "/data" }] }] },
            "status": { "phase": phase, "containerStatuses": [{ "name": "main", "ready": ready, "restartCount": 0, "image": "", "imageID": "" }] } }))
    };
    let pods = [
        one("down", "shop", true, "Running", false),
        one("starting", "shop", true, "Pending", false),
        one("half", "shop", true, "Running", false),
        one("half", "shop", true, "Running", true),
        one("web", "shop", false, "Running", false),
        one("job", "shop", true, "Succeeded", false),
        one("own", SYSTEM[0], true, "Running", false),
    ];
    assert_eq!(not_ready(&pods), ["down", "starting"].map(|name| format!("shop.{name}: it is not ready, so this app could not look into it")));
}

#[test]
fn the_password_is_read_from_the_start_command() {
    let of = |command: serde_json::Value| password_of(&serde_json::from_value(json!({ "name": "c", "command": command, "args": [] })).unwrap());
    assert_eq!(of(json!(["redis-server", "--requirepass", "$(PASS)"])), "$(PASS)");
    assert_eq!(of(json!(["sh", "-c", "exec redis-server --save '' --requirepass \"$PASS\""])), "$PASS");
    assert_eq!(of(json!(["redis-server"])), "");
}
