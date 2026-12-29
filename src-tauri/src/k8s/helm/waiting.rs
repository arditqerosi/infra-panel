//! Objects that only a program of the package can clean up (they have a finalizer). Helm deletes
//! the program and them at once, and they then wait for it for ever. So they go first.

use super::compare::{find, objects_api, text};
use k8s_openapi::jiff::Timestamp;
use kube::api::DeleteParams;
use kube::Client;
use serde_json::Value;
use std::time::Duration;

const GONE_WITHIN: i64 = 180;

/// Kubernetes cleans up after its own types itself.
fn is_own_type(object: &Value) -> bool {
    text(object, "/apiVersion").split_once('/').is_some_and(|(group, _)| group.contains('.') && !group.ends_with(".k8s.io"))
}

fn explain(left: &[&Value], namespace: &str) -> String {
    let commands: Vec<String> = left
        .iter()
        .map(|one| {
            let group = text(one, "/apiVersion").split('/').next().unwrap_or_default();
            let own = text(one, "/metadata/namespace");
            let place = if own.is_empty() { namespace } else { own };
            format!("kubectl patch {}.{group} {} -n {place} --type merge -p '{{\"metadata\":{{\"finalizers\":null}}}}'", text(one, "/kind"), text(one, "/metadata/name"))
        })
        .collect();
    format!(
        "These objects wait for a program that should clean up after them, and it does not. The rest of the package was not removed. When that program is gone for good, this lets them go without the cleaning up. Then remove the package again:\n{}",
        commands.join("\n")
    )
}

pub async fn delete_first(client: &Client, namespace: &str, all: &[Value]) -> Result<(), String> {
    let own: Vec<&Value> = all.iter().filter(|one| is_own_type(one)).collect();
    let mut waiting = Vec::new();
    for object in own {
        let Some((api, live)) = find(client, namespace, object).await? else { continue };
        if live.metadata.finalizers.iter().flatten().next().is_none() {
            continue;
        }
        let deleted = tokio::time::timeout(crate::k8s::rights::ANSWER_WITHIN, api.delete(text(object, "/metadata/name"), &DeleteParams::default())).await;
        match deleted {
            Ok(Ok(_)) => waiting.push(object),
            Ok(Err(kube::Error::Api(status))) if status.code == 404 => {}
            Ok(Err(e)) => return Err(super::program_error(e)),
            Err(_) => return Err("The cluster did not answer".to_string()),
        }
    }
    let until = Timestamp::now().as_second() + GONE_WITHIN;
    while !waiting.is_empty() {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let mut left = Vec::new();
        for object in waiting {
            let api = objects_api(client, namespace, object).await?;
            let found = tokio::time::timeout(crate::k8s::rights::ANSWER_WITHIN, api.get_opt(text(object, "/metadata/name"))).await;
            // No answer now is not "gone".
            if !matches!(found, Ok(Ok(None))) {
                left.push(object);
            }
        }
        if !left.is_empty() && Timestamp::now().as_second() > until {
            return Err(explain(&left, namespace));
        }
        waiting = left;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/waiting.rs"]
mod tests;
