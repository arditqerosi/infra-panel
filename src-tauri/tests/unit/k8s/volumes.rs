use super::*;
use k8s_openapi::api::core::v1::Pod;
use std::sync::Arc;

pub(super) fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

fn claim(name: &str, spec: &str, phase: &str) -> PersistentVolumeClaim {
    yaml(&format!("metadata: {{ name: {name}, namespace: shop }}\nspec: {spec}\nstatus: {{ phase: {phase} }}"))
}

#[test]
fn says_who_uses_a_claim_and_why_one_is_stuck() {
    let classes: Vec<StorageClass> = vec![yaml(
        "metadata: { name: disk }\nprovisioner: x\nvolumeBindingMode: WaitForFirstConsumer",
    )];
    let inputs = Inputs {
        pods: vec![Arc::new(yaml::<Pod>(
            "metadata: { name: db-0, namespace: shop, ownerReferences: [{ apiVersion: apps/v1, kind: StatefulSet, name: db, uid: x }] }
spec: { containers: [], volumes: [{ name: data, persistentVolumeClaim: { claimName: data } }] }",
        ))],
        ..Default::default()
    };
    let claims = vec![
        claim("data", "{ storageClassName: disk, volumeName: pv-1, resources: { requests: { storage: 1Gi } } }", "Bound"),
        claim("idle", "{ storageClassName: disk }", "Pending"),
        claim("typo", "{ storageClassName: dsik }", "Pending"),
        claim("bare", "{}", "Pending"),
        claim("shared", "{ volumeName: pv-2 }", "Bound"),
    ];
    let volumes: Vec<PersistentVolume> = vec![
        yaml("metadata: { name: pv-1 }\nspec: {}\nstatus: { phase: Bound }"),
        yaml("metadata: { name: pv-2 }\nspec: { hostPath: { path: /x } }\nstatus: { phase: Bound }"),
        yaml("metadata: { name: pv-3 }\nspec: { persistentVolumeReclaimPolicy: Retain, capacity: { storage: 2Gi }, claimRef: { namespace: shop, name: old } }\nstatus: { phase: Released }"),
        yaml("metadata: { name: pv-4 }\nspec: { claimRef: { namespace: other, name: old } }\nstatus: { phase: Released }"),
    ];
    let measure = |claim: &str| VolumeUsage { namespace: "shop".into(), claim: claim.into(), used: 50, capacity: 100, on_node_disk: false };
    let (claims, free) =
        build(claims, volumes, Some(&classes), Some(&["shop".to_string()]), &inputs, &[measure("data"), measure("shared")]);
    let find = |name: &str| claims.iter().find(|c| c.name == name).unwrap();
    assert_eq!(find("data").used_by, vec!["StatefulSet/shop/db"]);
    assert_eq!((find("data").used, find("data").size), (Some(50), Some(1 << 30)));
    assert!(find("idle").reason.as_ref().unwrap().contains("first pod"));
    assert!(find("typo").reason.as_ref().unwrap().contains("dsik does not exist"));
    assert!(find("bare").reason.as_ref().unwrap().contains("no default"));
    assert!(find("shared").on_node_disk && find("shared").used.is_none(), "the node's figures are not the claim's");
    assert_eq!(free.len(), 1, "a volume of a namespace that is not shown stays out");
    assert_eq!(free[0].last_claim.as_deref(), Some("shop/old"));
    assert!(free[0].reason.as_ref().unwrap().contains("Retain"));
}

#[tokio::test]
async fn the_forecast_uses_what_was_recorded() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', '')").execute(&pool).await.unwrap();
    let now = Utc::now().timestamp() / HOUR * HOUR;
    for hour in 0..49 {
        sqlx::query("INSERT INTO volume_metrics VALUES ('c', 'shop', 'data', ?, ?)")
            .bind(now - (48 - hour) * HOUR)
            .bind(50.0 + 2.0 * hour as f64 / 24.0)
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut claims = vec![
        ClaimInfo { namespace: "shop".into(), name: "data".into(), used: Some(1), ..Default::default() },
        ClaimInfo { namespace: "shop".into(), name: "new".into(), used: Some(1), ..Default::default() },
    ];
    forecast(&pool, "c", &mut claims).await.unwrap();
    assert!((claims[0].days_until_full.unwrap() - 23.0).abs() < 0.01);
    assert_eq!(claims[1].days_until_full, None);
    let usage = VolumeUsage { namespace: "shop".into(), claim: "new".into(), used: 3, capacity: 4, on_node_disk: false };
    record(&pool, "c", &[usage.clone(), VolumeUsage { claim: "folder".into(), on_node_disk: true, ..usage }]).await;
    let kept: Vec<(String, f64)> = sqlx::query_as("SELECT claim, used FROM volume_metrics WHERE claim <> 'data'").fetch_all(&pool).await.unwrap();
    assert_eq!(kept, vec![("new".to_string(), 75.0)]);
}

#[test]
fn finds_the_volumes_that_only_one_node_has() {
    let volume = |hosts: &[&str]| -> PersistentVolume {
        serde_json::from_value(serde_json::json!({
            "metadata": { "name": "pvc-1" },
            "spec": {
                "capacity": { "storage": "1Gi" },
                "claimRef": { "namespace": "data", "name": "kafka-1" },
                "local": { "path": "/x" },
                "nodeAffinity": { "required": { "nodeSelectorTerms": [{ "matchExpressions": [{ "key": "kubernetes.io/hostname", "operator": "In", "values": hosts }] }] } }
            }
        }))
        .unwrap()
    };
    assert!(bound_to(&volume(&["a"]), "a"));
    assert!(!bound_to(&volume(&["b"]), "a"));
    assert!(!bound_to(&volume(&["a", "b"]), "a"), "another node has it too");
    assert!(!bound_to(&PersistentVolume::default(), "a"));
    assert_eq!(local(&volume(&["a"])), LocalVolume { claim: "data/kafka-1".into(), size: Some(1 << 30), managed_by: None });
}

#[test]
fn a_lost_claim_is_replaced_by_the_same_one_without_its_volume() {
    let volume: PersistentVolume = serde_json::from_value(serde_json::json!({ "metadata": { "name": "pvc-1" }, "spec": { "persistentVolumeReclaimPolicy": "Delete" } })).unwrap();
    let claim = |owner: &str| -> PersistentVolumeClaim {
        serde_json::from_value(serde_json::json!({
            "metadata": {
                "name": "d-db-0", "namespace": "data", "uid": "old", "resourceVersion": "7", "labels": { "app": "db" }, "finalizers": ["kubernetes.io/pvc-protection"],
                "annotations": { "pv.kubernetes.io/bind-completed": "yes", "volume.kubernetes.io/selected-node": "c5", "team": "a" },
                "ownerReferences": [{ "apiVersion": "x/v1", "kind": owner, "name": "db", "uid": "o", "controller": true }]
            },
            "spec": { "accessModes": ["ReadWriteOnce"], "volumeName": "pvc-1", "storageClassName": "local-path", "resources": { "requests": { "storage": "1Gi" } } },
            "status": { "phase": "Bound" }
        }))
        .unwrap()
    };
    let lost = lost_claim(&volume, claim("StatefulSet")).unwrap();
    assert_eq!((lost.uid.as_str(), lost.volume.as_str(), lost.delete_volume, lost.name().as_str()), ("old", "pvc-1", true, "data/d-db-0"));
    let new = serde_json::to_value(&lost.replacement).unwrap();
    assert_eq!(new["metadata"]["annotations"], serde_json::json!({ "team": "a" }));
    assert_eq!(new["metadata"]["labels"]["app"], "db");
    assert_eq!(new["spec"]["storageClassName"], "local-path");
    for gone in [&new["metadata"]["uid"], &new["metadata"]["resourceVersion"], &new["metadata"]["finalizers"], &new["spec"]["volumeName"], &new["status"]] {
        assert!(gone.is_null());
    }
    assert!(lost_claim(&volume, claim("Cluster")).is_none(), "an operator replaces its claims itself");
}
