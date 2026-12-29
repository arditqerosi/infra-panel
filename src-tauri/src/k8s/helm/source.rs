//! Helm does not keep where a chart came from. This app notes it in the cluster, so that it does
//! not depend on this computer's database.

use super::hide;
use crate::k8s::rights::{shown, within, READ_ROLE};
use k8s_openapi::api::core::v1::ConfigMap;
use kube::api::{ListParams, Patch, PatchParams, PostParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// In the release's namespace: one key per release, with a `HelmSource` as JSON.
const SOURCES: &str = "infra-panel-helm";
const WRITE: &str = "It needs the right to create and patch ConfigMaps in that namespace.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HelmSource {
    /// The address of the chart repository, or `oci://…` of the chart.
    pub source: String,
    pub chart: String,
}

pub(super) fn source_of(map: Option<&ConfigMap>, name: &str) -> Result<Option<HelmSource>, String> {
    let Some(text) = map.and_then(|map| map.data.as_ref()).and_then(|data| data.get(name)) else {
        return Ok(None);
    };
    let found: HelmSource = serde_json::from_str(text).map_err(|_| format!("The note about it in the ConfigMap {SOURCES} is not in a form this app knows"))?;
    Ok(Some(HelmSource { source: hide::text(found.source), chart: hide::text(found.chart) }))
}

pub async fn source(client: &Client, namespace: &str, name: &str) -> Result<Option<HelmSource>, String> {
    let api = Api::<ConfigMap>::namespaced(client.clone(), namespace);
    let map = within("read where a package came from", READ_ROLE, api.get_opt(SOURCES)).await?;
    source_of(map.as_ref(), name)
}

/// The notes of all shown namespaces.
pub async fn notes(client: &Client, namespaces: Option<&[String]>) -> Result<BTreeMap<String, ConfigMap>, String> {
    let params = ListParams::default().fields(&format!("metadata.name={SOURCES}"));
    let maps = within("read where packages came from", READ_ROLE, Api::<ConfigMap>::all(client.clone()).list(&params)).await?;
    let named = maps.items.into_iter().filter_map(|map| Some((map.metadata.namespace.clone()?, map)));
    Ok(named.filter(|(namespace, _)| shown(namespaces, Some(namespace))).collect())
}

/// `None` takes the note away. The notes of other packages stay.
pub async fn note(client: &Client, namespace: &str, name: &str, source: Option<&HelmSource>) -> Result<(), String> {
    let api = Api::<ConfigMap>::namespaced(client.clone(), namespace);
    let value = source.map(serde_json::to_string).transpose().map_err(|e| e.to_string())?;
    let what = "note where a package came from";
    if within(what, WRITE, api.get_opt(SOURCES)).await?.is_none() {
        let Some(value) = &value else { return Ok(()) };
        let map = ConfigMap {
            metadata: kube::core::ObjectMeta { name: Some(SOURCES.to_string()), ..Default::default() },
            data: Some(BTreeMap::from([(name.to_string(), value.clone())])),
            ..Default::default()
        };
        match tokio::time::timeout(crate::k8s::rights::ANSWER_WITHIN, api.create(&PostParams::default(), &map)).await {
            // Somebody else made it in between: then it is changed below.
            Ok(Err(kube::Error::Api(status))) if status.code == 409 => {}
            Ok(made) => return made.map(|_| ()).map_err(|e| crate::k8s::rights::explain(what, WRITE, e)),
            Err(_) => return Err(format!("Could not {what}: no answer")),
        }
    }
    let patch = Patch::Merge(json!({ "data": { name: value } }));
    within(what, WRITE, api.patch(SOURCES, &PatchParams::default(), &patch)).await.map(|_| ())
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/source.rs"]
mod tests;
