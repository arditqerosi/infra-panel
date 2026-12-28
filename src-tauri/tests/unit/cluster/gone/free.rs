use super::*;

#[tokio::test]
async fn a_claim_that_was_being_replaced_is_not_forgotten() {
    let pool = crate::live_tests::pool().await;
    crate::cluster::repository::save(&pool, &crate::cluster::model::Cluster { id: "c".into(), ..crate::live_tests::cluster() }).await.unwrap();
    let claim = |uid: &str| -> LostClaim { serde_json::from_value(json!({ "uid": uid, "volume": "v", "delete_volume": false, "replacement": { "metadata": { "namespace": "shop", "name": uid } } })).unwrap() };
    assert!(unfinished(&pool, "c", "n1").await.unwrap().is_empty());
    remember(&pool, "c", "n1", &[claim("a")]).await.unwrap();
    remember(&pool, "c", "n1", &[claim("a"), claim("b")]).await.unwrap();
    let names: Vec<String> = unfinished(&pool, "c", "n1").await.unwrap().iter().map(LostClaim::name).collect();
    assert_eq!(names, ["shop/a", "shop/b"]);
    assert!(unfinished(&pool, "c", "n2").await.unwrap().is_empty());
    forget(&pool, "c", "n1").await.unwrap();
    assert!(unfinished(&pool, "c", "n1").await.unwrap().is_empty());
}

#[test]
fn knows_a_server_that_was_given_up() {
    let node = |taints: serde_json::Value| -> Node { serde_json::from_value(json!({ "spec": { "taints": taints } })).unwrap() };
    assert!(is_freed(&node(json!([{ "key": OUT_OF_SERVICE, "effect": "NoExecute" }]))));
    assert!(!is_freed(&node(json!([{ "key": "node.kubernetes.io/unreachable", "effect": "NoExecute" }]))));
}

#[test]
fn other_taints_of_a_server_stay() {
    let own = Taint { key: "gpu".into(), value: Some("yes".into()), effect: "NoSchedule".into(), time_added: None };
    let out = changed(vec![own.clone()], true);
    assert_eq!(out.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["gpu", OUT_OF_SERVICE]);
    assert_eq!(changed(out.clone(), true), out, "twice is once");
    assert_eq!(changed(out, false), [own]);
}
