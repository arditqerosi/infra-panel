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
    assert_eq!(left_out(&mounts, &told), ["shop.store: volume files has no database that this app knows"]);
}

#[test]
fn the_password_is_read_from_the_start_command() {
    let of = |command: serde_json::Value| password_of(&serde_json::from_value(json!({ "name": "c", "command": command, "args": [] })).unwrap());
    assert_eq!(of(json!(["redis-server", "--requirepass", "$(PASS)"])), "$(PASS)");
    assert_eq!(of(json!(["sh", "-c", "exec redis-server --save '' --requirepass \"$PASS\""])), "$PASS");
    assert_eq!(of(json!(["redis-server"])), "");
}

#[tokio::test]
async fn only_a_complete_file_becomes_a_backup() {
    let path = std::env::temp_dir().join(format!("end-{}", uuid::Uuid::new_v4()));
    for (text, good) in [(&b"data"[..], false), (END, false), (b"da", false)] {
        tokio::fs::write(&path, text).await.unwrap();
        assert_eq!(take_off_the_end(&path).await.is_ok(), good);
    }
    tokio::fs::write(&path, [b"data", END].concat()).await.unwrap();
    take_off_the_end(&path).await.unwrap();
    assert_eq!(tokio::fs::read(&path).await.unwrap(), b"data");
    tokio::fs::remove_file(&path).await.unwrap();
}

#[tokio::test]
async fn a_changed_schedule_starts_anew_and_a_changed_place_does_not() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
    assert_eq!(settings(&pool, "c").await.unwrap(), Settings::default());
    let mut own = Settings { schedule: Some("daily".into()), ..Default::default() };
    save(&pool, "c", &own).await.unwrap();
    sqlx::query("UPDATE cluster_backups SET since = 'long ago', error = 'e'").execute(&pool).await.unwrap();
    own.before_deploy = true;
    save(&pool, "c", &own).await.unwrap();
    let kept = state(&pool, "c").await.unwrap().unwrap();
    assert_eq!((kept.since.as_str(), kept.error.as_deref()), ("long ago", Some("e")));
    own.hour = 5;
    save(&pool, "c", &own).await.unwrap();
    let anew = state(&pool, "c").await.unwrap().unwrap();
    assert!(anew.since != "long ago" && anew.error.is_none());
    assert_eq!(settings(&pool, "c").await.unwrap(), own);
    own.hour = 24;
    assert!(save(&pool, "c", &own).await.is_err());
}
