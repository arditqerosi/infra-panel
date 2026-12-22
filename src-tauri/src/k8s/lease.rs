//! A deploy lock that lives in the cluster, so two deployers (this panel on two machines, or the
//! panel and CI) cannot run at the same time. It is a `coordination.k8s.io` Lease: whoever holds
//! it renews it, and a holder that died loses it when the lease runs out.

use k8s_openapi::api::coordination::v1::{Lease, LeaseSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{MicroTime, ObjectMeta};
use k8s_openapi::jiff::Timestamp;
use kube::api::{DeleteParams, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::Serialize;
use serde_json::json;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const TTL_SECONDS: i32 = 90;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LockInfo {
    pub holder: String,
    pub since: Option<String>,
    pub expired: bool,
}

pub fn describe(lease: &Lease, now: Timestamp) -> Option<LockInfo> {
    let spec = lease.spec.as_ref()?;
    let holder = spec.holder_identity.clone().filter(|h| !h.is_empty())?;
    let ttl = spec.lease_duration_seconds.unwrap_or(TTL_SECONDS) as i64;
    let renewed = spec.renew_time.as_ref().or(spec.acquire_time.as_ref());
    let expired = match renewed {
        Some(time) => now.as_second() - time.0.as_second() > ttl,
        None => true,
    };
    Some(LockInfo {
        holder,
        since: spec.acquire_time.as_ref().map(|t| t.0.to_string()),
        expired,
    })
}

pub async fn status(client: &Client, namespace: &str, name: &str) -> Result<Option<LockInfo>, String> {
    let lease = Api::<Lease>::namespaced(client.clone(), namespace)
        .get_opt(name)
        .await
        .map_err(|e| e.to_string())?;
    Ok(lease.and_then(|lease| describe(&lease, Timestamp::now())))
}

pub struct LeaseGuard {
    api: Api<Lease>,
    name: String,
    holder: String,
    renewing: CancellationToken,
}

fn spec(holder: &str, acquired: Timestamp) -> LeaseSpec {
    LeaseSpec {
        holder_identity: Some(holder.to_string()),
        lease_duration_seconds: Some(TTL_SECONDS),
        acquire_time: Some(MicroTime(acquired)),
        renew_time: Some(MicroTime(Timestamp::now())),
        ..Default::default()
    }
}

pub async fn acquire(client: &Client, namespace: &str, name: &str, holder: &str) -> Result<LeaseGuard, String> {
    let api = Api::<Lease>::namespaced(client.clone(), namespace);
    let now = Timestamp::now();

    match api.get_opt(name).await.map_err(|e| format!("Deploy lock: {e}"))? {
        Some(mut lease) => {
            if let Some(lock) = describe(&lease, now) {
                if !lock.expired && lock.holder != holder {
                    return Err(format!(
                        "A deploy is already running: locked by {} since {}",
                        lock.holder,
                        lock.since.unwrap_or_else(|| "an unknown time".to_string())
                    ));
                }
            }
            // Replacing with the version we read makes the API refuse us if somebody else took
            // the lock in between.
            lease.spec = Some(spec(holder, now));
            api.replace(name, &PostParams::default(), &lease)
                .await
                .map_err(|e| format!("Deploy lock was taken by someone else: {e}"))?;
        }
        None => {
            let lease = Lease {
                metadata: ObjectMeta {
                    name: Some(name.to_string()),
                    namespace: Some(namespace.to_string()),
                    ..Default::default()
                },
                spec: Some(spec(holder, now)),
            };
            api.create(&PostParams::default(), &lease)
                .await
                .map_err(|e| format!("Deploy lock was taken by someone else: {e}"))?;
        }
    }

    let renewing = CancellationToken::new();
    {
        let api = api.clone();
        let name = name.to_string();
        let renewing = renewing.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = renewing.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(TTL_SECONDS as u64 / 3)) => {}
                }
                let patch = json!({ "spec": { "renewTime": MicroTime(Timestamp::now()) } });
                let _ = api.patch(&name, &PatchParams::default(), &Patch::Merge(&patch)).await;
            }
        });
    }

    Ok(LeaseGuard {
        api,
        name: name.to_string(),
        holder: holder.to_string(),
        renewing,
    })
}

impl LeaseGuard {
    pub async fn release(self) {
        self.renewing.cancel();
        if let Ok(Some(lease)) = self.api.get_opt(&self.name).await {
            let ours = lease
                .spec
                .as_ref()
                .and_then(|s| s.holder_identity.as_deref())
                == Some(self.holder.as_str());
            if ours {
                let _ = self.api.delete(&self.name, &DeleteParams::default()).await;
            }
        }
    }
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        self.renewing.cancel();
    }
}

/// Removes a lock whatever its holder: for a deployer that crashed without releasing it.
pub async fn force_release(client: &Client, namespace: &str, name: &str) -> Result<(), String> {
    Api::<Lease>::namespaced(client.clone(), namespace)
        .delete(name, &DeleteParams::default())
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(holder: &str, renewed_seconds_ago: i64, now: Timestamp) -> Lease {
        let renewed = Timestamp::from_second(now.as_second() - renewed_seconds_ago).unwrap();
        Lease {
            metadata: ObjectMeta::default(),
            spec: Some(LeaseSpec {
                holder_identity: Some(holder.to_string()),
                lease_duration_seconds: Some(TTL_SECONDS),
                acquire_time: Some(MicroTime(renewed)),
                renew_time: Some(MicroTime(renewed)),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn a_fresh_lease_is_held() {
        let now = Timestamp::now();
        let lock = describe(&lease("ci", 10, now), now).unwrap();
        assert_eq!(lock.holder, "ci");
        assert!(!lock.expired);
    }

    #[test]
    fn a_lease_nobody_renews_runs_out() {
        let now = Timestamp::now();
        assert!(describe(&lease("ci", 600, now), now).unwrap().expired);
    }

    #[test]
    fn a_lease_without_holder_is_free() {
        let now = Timestamp::now();
        assert_eq!(describe(&lease("", 10, now), now), None);
    }
}
