//! Volumes: what claims there are, who uses them, how full they are, and what is stuck.
//! Only reads: the panel never deletes a claim or a volume.

use crate::db::DbPool;
use crate::k8s::quantity;
use crate::k8s::snapshot::{pod_workload_id, replicaset_owners, Inputs};
use crate::runtime::model::VolumeUsage;
use crate::server::history::days_until_full;
use chrono::Utc;
use k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim};
use k8s_openapi::api::storage::v1::StorageClass;
use kube::api::ListParams;
use kube::{Api, Client};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

const DEFAULT_CLASS: &str = "storageclass.kubernetes.io/is-default-class";
const ANSWER_WITHIN: Duration = Duration::from_secs(15);

const HOUR: i64 = 60 * 60;
/// What the forecast looks back at, and a day to spare.
const KEEP_SECONDS: i64 = 8 * 24 * HOUR;
/// A volume fills up slowly; the forecast works with hours.
const RECORD_EVERY: i64 = 10 * 60;

#[derive(Debug, Clone, Default, Serialize)]
pub struct ClaimInfo {
    pub namespace: String,
    pub name: String,
    /// `Bound`, `Pending`, `Lost` or `Terminating`
    pub status: String,
    /// Why it is not in use yet, or not gone yet.
    pub reason: Option<String>,
    pub size: Option<i64>,
    pub class: Option<String>,
    pub access: Vec<String>,
    /// Workload ids.
    pub used_by: Vec<String>,
    pub used: Option<i64>,
    pub capacity: Option<i64>,
    /// A folder on the node: it is full when the node's disk is.
    pub on_node_disk: bool,
    pub days_until_full: Option<f64>,
    pub created_at: Option<String>,
}

/// A volume that no claim holds.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FreeVolume {
    pub name: String,
    pub status: String,
    pub reason: Option<String>,
    pub size: Option<i64>,
    pub class: Option<String>,
    /// `namespace/name` of the claim that had it.
    pub last_claim: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Volumes {
    pub claims: Vec<ClaimInfo>,
    pub free: Vec<FreeVolume>,
    /// What could not be read; the rest is still shown.
    pub errors: Vec<String>,
}

fn size(quantities: Option<&std::collections::BTreeMap<String, k8s_openapi::apimachinery::pkg::api::resource::Quantity>>) -> Option<i64> {
    quantities?.get("storage").and_then(|q| quantity::bytes(&q.0))
}

/// Workloads by the claim that their pods mount.
fn users(inputs: &Inputs) -> HashMap<(String, String), BTreeSet<String>> {
    let owners = replicaset_owners(&inputs.replicasets);
    let mut users: HashMap<(String, String), BTreeSet<String>> = HashMap::new();
    for pod in &inputs.pods {
        // A pod that ended keeps its volumes in its description only.
        let ended = pod.status.as_ref().and_then(|s| s.phase.as_deref()).is_some_and(|p| p == "Succeeded" || p == "Failed");
        if ended {
            continue;
        }
        for volume in pod.spec.iter().flat_map(|s| s.volumes.iter().flatten()) {
            let claim = match (&volume.persistent_volume_claim, &volume.ephemeral) {
                (Some(claim), _) => claim.claim_name.clone(),
                (None, Some(_)) => format!("{}-{}", pod.metadata.name.as_deref().unwrap_or_default(), volume.name),
                _ => continue,
            };
            let namespace = pod.metadata.namespace.clone().unwrap_or_default();
            users.entry((namespace, claim)).or_default().insert(pod_workload_id(pod, &owners));
        }
    }
    users
}

/// Why a claim has no volume.
fn pending(claim: &PersistentVolumeClaim, classes: Option<&[StorageClass]>, used: bool, inputs: &Inputs) -> Option<String> {
    let class = claim.spec.as_ref().and_then(|s| s.storage_class_name.as_deref());
    if let Some(classes) = classes {
        let found = match class {
            // An empty name asks for a volume that somebody made by hand.
            Some("") => return Some("Waits for a volume made by hand that fits".to_string()),
            Some(name) => {
                let found = classes.iter().find(|c| c.metadata.name.as_deref() == Some(name));
                if found.is_none() {
                    return Some(format!("The storage class {name} does not exist"));
                }
                found
            }
            None => {
                let default = classes.iter().find(|c| {
                    c.metadata.annotations.as_ref().and_then(|a| a.get(DEFAULT_CLASS)).is_some_and(|v| v == "true")
                });
                if default.is_none() {
                    return Some("It names no storage class, and the cluster has no default one".to_string());
                }
                default
            }
        };
        let waits = found.and_then(|c| c.volume_binding_mode.as_deref()) == Some("WaitForFirstConsumer");
        if waits && !used {
            return Some("Gets its volume when the first pod uses it".to_string());
        }
    }
    let about = |event: &&std::sync::Arc<k8s_openapi::api::core::v1::Event>| {
        let object = &event.involved_object;
        object.kind.as_deref() == Some("PersistentVolumeClaim")
            && object.name == claim.metadata.name
            && object.namespace == claim.metadata.namespace
    };
    let at = |event: &std::sync::Arc<k8s_openapi::api::core::v1::Event>| {
        event.last_timestamp.as_ref().map(|t| t.0.to_string()).or(event.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()))
    };
    inputs.events.iter().filter(about).max_by_key(|e| at(e)).and_then(|e| e.message.clone())
}

fn build(
    claims: Vec<PersistentVolumeClaim>,
    volumes: Vec<PersistentVolume>,
    classes: Option<&[StorageClass]>,
    namespaces: Option<&[String]>,
    inputs: &Inputs,
    usage: &[VolumeUsage],
) -> (Vec<ClaimInfo>, Vec<FreeVolume>) {
    let wanted = |namespace: &str| namespaces.is_none_or(|list| list.iter().any(|n| n == namespace));
    let users = users(inputs);
    let by_name: HashMap<&str, &PersistentVolume> =
        volumes.iter().filter_map(|v| Some((v.metadata.name.as_deref()?, v))).collect();
    let mut infos: Vec<ClaimInfo> = claims
        .iter()
        .filter(|c| wanted(c.metadata.namespace.as_deref().unwrap_or_default()))
        .map(|claim| {
            let namespace = claim.metadata.namespace.clone().unwrap_or_default();
            let name = claim.metadata.name.clone().unwrap_or_default();
            let (spec, status) = (claim.spec.as_ref(), claim.status.as_ref());
            let used_by: Vec<String> =
                users.get(&(namespace.clone(), name.clone())).into_iter().flatten().cloned().collect();
            let phase = status.and_then(|s| s.phase.clone()).unwrap_or_else(|| "Pending".to_string());
            let (phase, reason) = if claim.metadata.deletion_timestamp.is_some() {
                let why = if used_by.is_empty() { "Is being deleted" } else { "Is deleted once nothing uses it any more" };
                ("Terminating".to_string(), Some(why.to_string()))
            } else {
                let reason = match phase.as_str() {
                    "Pending" => pending(claim, classes, !used_by.is_empty(), inputs),
                    "Lost" => Some("Its volume is gone".to_string()),
                    _ => None,
                };
                (phase, reason)
            };
            let volume = spec.and_then(|s| s.volume_name.as_deref()).and_then(|v| by_name.get(v)).and_then(|v| v.spec.as_ref());
            let measured = usage.iter().find(|u| u.namespace == namespace && u.claim == name);
            let on_node_disk = volume.is_some_and(|v| v.host_path.is_some()) || measured.is_some_and(|m| m.on_node_disk);
            let measured = measured.filter(|_| !on_node_disk);
            ClaimInfo {
                status: phase,
                reason,
                size: size(status.and_then(|s| s.capacity.as_ref()))
                    .or(size(spec.and_then(|s| s.resources.as_ref()).and_then(|r| r.requests.as_ref()))),
                class: spec.and_then(|s| s.storage_class_name.clone()).filter(|c| !c.is_empty()),
                access: spec.and_then(|s| s.access_modes.clone()).unwrap_or_default(),
                used_by,
                used: measured.map(|m| m.used),
                capacity: measured.map(|m| m.capacity),
                on_node_disk,
                days_until_full: None,
                created_at: claim.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()),
                namespace,
                name,
            }
        })
        .collect();
    infos.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));

    let mut free: Vec<FreeVolume> = volumes
        .iter()
        .filter_map(|volume| {
            let (spec, status) = (volume.spec.as_ref()?, volume.status.as_ref());
            let phase = status.and_then(|s| s.phase.clone()).unwrap_or_default();
            if phase == "Bound" {
                return None;
            }
            let claim = spec.claim_ref.as_ref();
            if claim.is_some_and(|c| !wanted(c.namespace.as_deref().unwrap_or_default())) {
                return None;
            }
            let message = status.and_then(|s| s.message.clone()).filter(|m| !m.is_empty());
            let reason = match phase.as_str() {
                "Released" if spec.persistent_volume_reclaim_policy.as_deref() == Some("Retain") => {
                    Some("Its claim is gone. It keeps its data until someone removes it by hand (policy Retain).".to_string())
                }
                "Released" => message.or(Some("Its claim is gone, and the storage has not removed it yet".to_string())),
                "Available" => Some("Waits for a claim that fits".to_string()),
                _ => message,
            };
            Some(FreeVolume {
                name: volume.metadata.name.clone().unwrap_or_default(),
                status: phase,
                reason,
                size: size(spec.capacity.as_ref()),
                class: spec.storage_class_name.clone().filter(|c| !c.is_empty()),
                last_claim: claim.map(|c| format!("{}/{}", c.namespace.as_deref().unwrap_or_default(), c.name.as_deref().unwrap_or_default())),
                created_at: volume.metadata.creation_timestamp.as_ref().map(|t| t.0.to_string()),
            })
        })
        .collect();
    free.sort_by(|a, b| a.name.cmp(&b.name));
    (infos, free)
}

async fn all<K>(client: &Client, what: &str) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    tokio::time::timeout(ANSWER_WITHIN, Api::<K>::all(client.clone()).list(&ListParams::default()))
        .await
        .map_err(|_| format!("{what}: no answer in {} s", ANSWER_WITHIN.as_secs()))?
        .map(|list| list.items)
        .map_err(|e| format!("{what}: {e}"))
}

pub async fn list(
    client: &Client,
    namespaces: Option<&[String]>,
    inputs: &Inputs,
    usage: &[VolumeUsage],
) -> Result<Volumes, String> {
    let (claims, volumes, classes) = tokio::join!(
        all::<PersistentVolumeClaim>(client, "claims"),
        all::<PersistentVolume>(client, "volumes"),
        all::<StorageClass>(client, "storage classes"),
    );
    let mut errors = Vec::new();
    let volumes = volumes.unwrap_or_else(|e| {
        errors.push(e);
        Vec::new()
    });
    let classes = classes.map_err(|e| errors.push(e)).ok();
    let (claims, free) = build(claims?, volumes, classes.as_deref(), namespaces, inputs, usage);
    Ok(Volumes { claims, free, errors })
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS volume_metrics (
            cluster_id TEXT NOT NULL REFERENCES clusters(id) ON DELETE CASCADE,
            namespace TEXT NOT NULL,
            claim TEXT NOT NULL,
            at INTEGER NOT NULL,
            used REAL NOT NULL,
            PRIMARY KEY (cluster_id, namespace, claim, at)
        ) WITHOUT ROWID",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub fn percent(usage: &VolumeUsage) -> Option<f64> {
    (usage.capacity > 0 && !usage.on_node_disk).then(|| (usage.used as f64 * 100.0 / usage.capacity as f64).clamp(0.0, 100.0))
}

/// Kept once in `RECORD_EVERY`, whatever the pace of the looks. A failed write is no reason to stop watching.
pub async fn record(pool: &DbPool, cluster_id: &str, usage: &[VolumeUsage]) {
    let at = Utc::now().timestamp() / RECORD_EVERY * RECORD_EVERY;
    for volume in usage {
        let Some(used) = percent(volume) else { continue };
        let _ = sqlx::query("INSERT OR REPLACE INTO volume_metrics (cluster_id, namespace, claim, at, used) VALUES (?, ?, ?, ?, ?)")
            .bind(cluster_id)
            .bind(&volume.namespace)
            .bind(&volume.claim)
            .bind(at)
            .bind(used)
            .execute(pool)
            .await;
    }
}

pub async fn forget_old(pool: &DbPool) {
    let _ = sqlx::query("DELETE FROM volume_metrics WHERE at < ?")
        .bind(Utc::now().timestamp() - KEEP_SECONDS)
        .execute(pool)
        .await;
}

/// Fills in when each volume is full, from what the background look recorded.
pub async fn forecast(pool: &DbPool, cluster_id: &str, claims: &mut [ClaimInfo]) -> Result<(), String> {
    for claim in claims.iter_mut().filter(|c| c.used.is_some()) {
        let points: Vec<(f64, f64)> = sqlx::query_as(
            "SELECT CAST(at / ?1 * ?1 AS REAL), AVG(used) FROM volume_metrics
             WHERE cluster_id = ?2 AND namespace = ?3 AND claim = ?4 GROUP BY 1 ORDER BY 1",
        )
        .bind(HOUR)
        .bind(cluster_id)
        .bind(&claim.namespace)
        .bind(&claim.name)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
        claim.days_until_full = days_until_full(&points);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
