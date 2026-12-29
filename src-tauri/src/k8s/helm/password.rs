//! Puts passwords into a Secret of their own, for charts that can read them from there. In Helm's
//! settings they would be saved again with every version of the package.

use crate::k8s::rights::within;
use k8s_openapi::api::core::v1::{Namespace, Secret};
use kube::api::PostParams;
use kube::core::ObjectMeta;
use kube::{Api, Client};
use std::collections::BTreeMap;

const WRITE: &str = "It needs the right to create Secrets in that namespace.";

fn valid(name: &str, more: &str) -> bool {
    !name.is_empty() && name.len() <= 253 && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// Never replaces one: something may use it.
pub async fn create(client: &Client, namespace: &str, name: &str, values: BTreeMap<String, String>) -> Result<(), String> {
    if !valid(name, "-.") || name.chars().any(|c| c.is_ascii_uppercase()) {
        return Err("The name of a Secret has small letters, digits, hyphens and dots".to_string());
    }
    if values.is_empty() || values.iter().any(|(key, value)| !valid(key, "-._") || value.is_empty()) {
        return Err("Give every password a name (letters, digits, hyphens, dots) and a value".to_string());
    }
    let namespaces = Api::<Namespace>::all(client.clone());
    let what = "create the namespace";
    let grant = "It needs the right to create namespaces.";
    if within(what, grant, namespaces.get_opt(namespace)).await?.is_none() {
        let new = Namespace { metadata: ObjectMeta { name: Some(namespace.to_string()), ..Default::default() }, ..Default::default() };
        within(what, grant, namespaces.create(&PostParams::default(), &new)).await?;
    }
    let secret = Secret {
        metadata: ObjectMeta { name: Some(name.to_string()), ..Default::default() },
        string_data: Some(values),
        ..Default::default()
    };
    match tokio::time::timeout(crate::k8s::rights::ANSWER_WITHIN, Api::<Secret>::namespaced(client.clone(), namespace).create(&PostParams::default(), &secret)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(kube::Error::Api(status))) if status.code == 409 => Err(format!("There is a Secret {name} already. Choose another name.")),
        Ok(Err(e)) => Err(crate::k8s::rights::explain("create the Secret", WRITE, e)),
        Err(_) => Err("Could not create the Secret: no answer".to_string()),
    }
}
