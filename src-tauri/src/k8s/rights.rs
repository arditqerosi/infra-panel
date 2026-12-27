//! Lists that say in plain words which right is missing, so that a refusal is never taken for
//! an empty list.

use k8s_openapi::serde::de::DeserializeOwned;
use kube::api::ListParams;
use kube::{Api, Client};
use std::time::Duration;

pub const ANSWER_WITHIN: Duration = Duration::from_secs(15);
/// For rights of the read role: clusters set up with an older version of the file lack the new ones.
pub const READ_ROLE: &str = "Its read role allows it: apply deploy/panel-rbac.yaml again.";

/// `what` completes "The panel may not …"; `grant` says how to allow it.
pub fn explain(what: &str, grant: &str, error: kube::Error) -> String {
    match error {
        kube::Error::Api(status) if status.code == 403 => {
            format!("The panel may not {what}. {grant}\nThe cluster says: {}", status.message)
        }
        other => format!("Could not {what}: {other}"),
    }
}

pub async fn within<T>(what: &str, grant: &str, call: impl std::future::Future<Output = kube::Result<T>>) -> Result<T, String> {
    tokio::time::timeout(ANSWER_WITHIN, call)
        .await
        .map_err(|_| format!("Could not {what}: no answer in {} s", ANSWER_WITHIN.as_secs()))?
        .map_err(|e| explain(what, grant, e))
}

/// All objects of a kind that the read role covers.
pub async fn list<K>(client: &Client, what: &str) -> Result<Vec<K>, String>
where
    K: kube::Resource<DynamicType = ()> + Clone + DeserializeOwned + std::fmt::Debug,
{
    let api = Api::<K>::all(client.clone());
    within(what, READ_ROLE, api.list(&ListParams::default())).await.map(|list| list.items)
}

pub fn shown(namespaces: Option<&[String]>, namespace: Option<&str>) -> bool {
    namespaces.is_none_or(|list| list.iter().any(|n| Some(n.as_str()) == namespace))
}
