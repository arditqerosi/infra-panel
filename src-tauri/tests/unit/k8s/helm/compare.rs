use super::*;

#[test]
fn reads_every_object_of_a_manifest() {
    let found = objects("---\n# Source: a\nkind: ConfigMap\n---\n\n---\nkind: RoleList\nitems: [{ kind: Role }, { kind: Role }]\n").unwrap();
    assert_eq!(found.iter().map(|one| text(one, "/kind")).collect::<Vec<_>>(), ["ConfigMap", "Role", "Role"]);
    assert!(objects("").unwrap().is_empty());
    let error = objects("password: s3cret\n  broken: [").unwrap_err();
    assert!(!error.contains("s3cret"));
}

#[test]
fn what_the_cluster_writes_is_no_change() {
    let before = json!({ "kind": "Service", "metadata": { "name": "a", "resourceVersion": "1", "generation": 1, "managedFields": [] }, "spec": { "x": 1 }, "status": {} });
    let mut after = before.clone();
    after["metadata"]["resourceVersion"] = json!("2");
    assert_eq!(change(&before, None, Some(&before), Some(&after)).effect, Effect::Same);
    after["spec"]["x"] = json!(2);
    let changed = change(&before, None, Some(&before), Some(&after));
    assert_eq!((changed.effect, changed.hidden_change), (Effect::Changed, false));
    assert!(changed.after.contains("x: 2") && !changed.after.contains("resourceVersion"));
}

#[test]
fn a_secret_shows_its_keys_only() {
    let secret = |value| json!({ "kind": "Secret", "metadata": { "name": "a" }, "data": { "plain-name": value } });
    let changed = change(&secret("b25l"), None, Some(&secret("b25l")), Some(&secret("dHdv")));
    assert!(changed.hidden_change && changed.after.contains("plain-name: (hidden)"));
    assert!(!format!("{changed:?}").contains("dHdv") && !format!("{changed:?}").contains("b25l"));
}

#[test]
fn a_conflict_names_who_and_what() {
    let message = "Apply failed with 1 conflict: conflict with \"panel\" with subresource \"scale\" using apps/v1: .spec.replicas";
    assert_eq!(conflict(message), "Set by \"panel\" with subresource \"scale\" using apps/v1: .spec.replicas");
}

#[test]
fn helm_marks_its_objects() {
    let sent = as_helm_sends(&json!({ "metadata": { "name": "a", "labels": { "x": "y" } } }), "shop", "web");
    assert_eq!(sent["metadata"]["labels"], json!({ "x": "y", "app.kubernetes.io/managed-by": "Helm" }));
    assert_eq!(text(&sent, "/metadata/annotations/meta.helm.sh~1release-name"), "web");
}

#[test]
fn shows_what_an_update_the_old_way_takes_out() {
    let old = json!({ "data": { "a": "1", "b": "2" }, "env": [{ "name": "X", "value": "1" }, { "name": "Y", "value": "2" }], "args": ["a", "b"] });
    let new = json!({ "data": { "a": "1" }, "env": [{ "name": "Y" }], "args": ["a"] });
    // Somebody else added `c` and `Z`. Those stay.
    let mut live = json!({ "data": { "a": "1", "b": "2", "c": "3" }, "env": [{ "name": "X", "value": "1" }, { "name": "Y", "value": "2" }, { "name": "Z" }], "args": ["a", "b"] });
    drop_gone(&mut live, &old, &new);
    assert_eq!(live, json!({ "data": { "a": "1", "c": "3" }, "env": [{ "name": "Y" }, { "name": "Z" }], "args": ["a"] }));
}

#[test]
fn a_hidden_change_is_told_next_to_a_visible_one() {
    let map = |password: &str, note: &str| json!({ "kind": "ConfigMap", "metadata": { "name": "a" }, "data": { "password": password, "note": note } });
    assert!(change(&map("one-secret", "a"), None, Some(&map("one-secret", "a")), Some(&map("two-secret", "b"))).hidden_change);
    assert!(!change(&map("one-secret", "a"), None, Some(&map("one-secret", "a")), Some(&map("one-secret", "b"))).hidden_change);
}
