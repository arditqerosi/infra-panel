use super::*;
use k8s_openapi::api::core::v1::Pod;
use std::sync::Arc;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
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

/// Reads as PANEL_TEST_PANEL_KUBECONFIG when it is given: the identity of deploy/panel-rbac.yaml.
/// PANEL_TEST_NODE is the node's container, where a volume of its own size is made.
#[tokio::test]
#[ignore]
async fn live_39_lists_volumes_and_how_full_they_are() {
    use crate::cluster::service::connect_once;
    use crate::live_tests;
    use kube::api::{DeleteParams, DynamicObject, Patch, PatchParams};
    let Ok(node) = std::env::var("PANEL_TEST_NODE") else { return };
    let in_node = |script: &str| {
        assert!(std::process::Command::new("docker").args(["exec", &node, "sh", "-c", script]).status().unwrap().success());
    };
    in_node("mkdir -p /run/panel-volume && dd if=/dev/zero of=/run/panel-volume/fill bs=1M count=20 2>/dev/null");
    let admin = live_tests::conn().await;
    let namespace: k8s_openapi::api::core::v1::Namespace = yaml("metadata: { name: panel-volumes }");
    let namespaces = Api::<k8s_openapi::api::core::v1::Namespace>::all(admin.client.clone());
    namespaces.create(&Default::default(), &namespace).await.unwrap();
    let objects = r#"
apiVersion: v1
kind: PersistentVolume
metadata: { name: panel-own }
spec:
  capacity: { storage: 1Gi }
  accessModes: [ReadWriteOnce]
  persistentVolumeReclaimPolicy: Retain
  storageClassName: panel-own
  local: { path: /run/panel-volume }
  nodeAffinity: { required: { nodeSelectorTerms: [{ matchExpressions: [{ key: kubernetes.io/os, operator: In, values: [linux] }] }] } }
---
apiVersion: v1
kind: PersistentVolumeClaim
metadata: { name: own, namespace: panel-volumes }
spec: { storageClassName: panel-own, volumeName: panel-own, accessModes: [ReadWriteOnce], resources: { requests: { storage: 1Gi } } }
---
apiVersion: v1
kind: PersistentVolumeClaim
metadata: { name: folder, namespace: panel-volumes }
spec: { accessModes: [ReadWriteOnce], resources: { requests: { storage: 1Gi } } }
---
apiVersion: v1
kind: PersistentVolumeClaim
metadata: { name: idle, namespace: panel-volumes }
spec: { accessModes: [ReadWriteOnce], resources: { requests: { storage: 1Gi } } }
---
apiVersion: v1
kind: PersistentVolumeClaim
metadata: { name: typo, namespace: panel-volumes }
spec: { storageClassName: no-such-class, accessModes: [ReadWriteOnce], resources: { requests: { storage: 1Gi } } }
---
apiVersion: v1
kind: Pod
metadata: { name: user, namespace: panel-volumes }
spec:
  terminationGracePeriodSeconds: 1
  containers:
    - name: main
      image: alpine:3
      imagePullPolicy: IfNotPresent
      command: [sleep, "600"]
      volumeMounts: [{ name: own, mountPath: /own }, { name: folder, mountPath: /folder }]
  volumes:
    - { name: own, persistentVolumeClaim: { claimName: own } }
    - { name: folder, persistentVolumeClaim: { claimName: folder } }
"#;
    for text in objects.split("---") {
        let object: DynamicObject = yaml(text);
        let plural = match object.types.as_ref().unwrap().kind.as_str() {
            "PersistentVolume" => "persistentvolumes",
            "PersistentVolumeClaim" => "persistentvolumeclaims",
            _ => "pods",
        };
        let kind = kube::api::GroupVersionKind::gvk("", "v1", &object.types.as_ref().unwrap().kind);
        let resource = kube::api::ApiResource::from_gvk_with_plural(&kind, plural);
        let api: Api<DynamicObject> = match object.metadata.namespace.as_deref() {
            Some(namespace) => Api::namespaced_with(admin.client.clone(), namespace, &resource),
            None => Api::all_with(admin.client.clone(), &resource),
        };
        api.patch(object.metadata.name.as_deref().unwrap(), &PatchParams::apply("panel-test"), &Patch::Apply(&object)).await.unwrap();
    }

    let conn = match std::env::var("PANEL_TEST_PANEL_KUBECONFIG") {
        Ok(path) => {
            let cluster = crate::cluster::model::Cluster { kubeconfig_path: Some(path), context: None, ..live_tests::cluster() };
            Arc::new(connect_once(&live_tests::pool().await, cluster).await.unwrap())
        }
        Err(_) => admin.clone(),
    };
    let watches = crate::k8s::watch::WatchManager::default();
    let watch = watches.ensure(conn.clone(), Arc::new(crate::events::testing::Collector::default())).await;
    let only = ["panel-volumes".to_string()];
    let mut seen = Volumes::default();
    // The kubelet measures volumes once a minute.
    for _ in 0..50 {
        let usage = watch.metrics().map(|m| m.volumes).unwrap_or_default();
        seen = list(&conn.client, Some(&only), &watch.inputs(), &usage).await.unwrap();
        if seen.claims.iter().any(|c| c.used.is_some()) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    println!("{seen:#?}");

    let pods = Api::<Pod>::namespaced(admin.client.clone(), "panel-volumes");
    pods.delete("user", &DeleteParams::default().grace_period(0)).await.unwrap();
    let claims = Api::<PersistentVolumeClaim>::namespaced(admin.client.clone(), "panel-volumes");
    claims.delete("own", &DeleteParams::default()).await.unwrap();
    let mut released = Vec::new();
    for _ in 0..20 {
        released = list(&conn.client, Some(&only), &watch.inputs(), &[]).await.unwrap().free;
        if released.iter().any(|v| v.status == "Released") {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    println!("{released:?}");
    namespaces.delete("panel-volumes", &DeleteParams::default()).await.unwrap();
    Api::<PersistentVolume>::all(admin.client.clone()).delete("panel-own", &DeleteParams::default()).await.unwrap();
    in_node("rm -r /run/panel-volume");

    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
    let find = |name: &str| seen.claims.iter().find(|c| c.name == name).unwrap();
    assert!(find("own").used.is_some_and(|used| used >= 20 << 20) && !find("own").on_node_disk);
    assert_eq!(find("own").used_by, vec!["Pod/panel-volumes/user"]);
    assert!(find("folder").on_node_disk && find("folder").used.is_none());
    assert!(find("idle").reason.as_ref().unwrap().contains("first pod"));
    assert!(find("typo").reason.as_ref().unwrap().contains("no-such-class does not exist"));
    assert_eq!(released.len(), 1);
    assert!(released[0].reason.as_ref().unwrap().contains("Retain"));
}
