//! One Helm release: its versions, its settings, and where its chart came from.

use super::compare::{identity, objects};
use super::source::{source, HelmSource};
use super::{fill_in, hide, latest_first, read, HelmRelease, AT_ONCE, GRANT, SECRET_TYPE};
use crate::k8s::rights::{shown, within};
use futures::{stream, StreamExt};
use k8s_openapi::api::core::v1::Secret;
use kube::api::ListParams;
use kube::core::ObjectMeta;
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Helm keeps 10 versions unless told otherwise.
const MAX_VERSIONS: usize = 20;

#[derive(Debug, Serialize)]
pub struct HelmDetails {
    /// Newest first, and never empty.
    pub versions: Vec<HelmRelease>,
    /// How many older versions were not read.
    pub older: usize,
    /// The own settings of the newest version as YAML, without what looks like a password.
    /// `None` = none were set, or `settings_problem` says why they are not known.
    pub settings: Option<String>,
    pub settings_problem: Option<String>,
    pub hidden: usize,
    pub source: Option<HelmSource>,
    pub source_problem: Option<String>,
}

#[derive(Deserialize)]
struct Settings {
    config: Option<Value>,
}

/// As YAML, and how many values were hidden.
fn settings(secret: Option<&Secret>) -> Result<(Option<String>, usize), String> {
    let config = read::<Settings>(secret)?.config;
    let Some(config) = config.filter(|config| config.as_object().is_some_and(|map| !map.is_empty())) else {
        return Ok((None, 0));
    };
    let (config, hidden) = hide::settings(config);
    let text = super::yaml::write(&config)?;
    Ok((Some(text), hidden))
}

pub async fn details(client: &Client, namespaces: Option<&[String]>, namespace: &str, name: &str) -> Result<HelmDetails, String> {
    if !shown(namespaces, Some(namespace)) {
        return Err(format!("The namespace {namespace} is not one of those shown here"));
    }
    let api = Api::<Secret>::namespaced(client.clone(), namespace);
    let params = ListParams::default().fields(SECRET_TYPE);
    let secrets = within("list Helm releases", GRANT, api.list_metadata(&params)).await?;
    let secrets: Vec<ObjectMeta> = secrets.items.into_iter().map(|s| s.metadata).collect();
    let mut found = latest_first(&secrets, name);
    if found.is_empty() {
        return Err(format!("{name} is no longer installed in {namespace}"));
    }
    let older = found.len().saturating_sub(MAX_VERSIONS);
    found.truncate(MAX_VERSIONS);

    let api = &api;
    let reads = found.into_iter().map(|(secret, release)| async move {
        let found = within("read a Helm release", GRANT, api.get_opt(&secret)).await;
        (release, found)
    });
    let (reads, source) = tokio::join!(stream::iter(reads).buffered(AT_ONCE).collect::<Vec<_>>(), source(client, namespace, name));

    let newest = reads.first().ok_or("No version was read")?;
    let own = newest.1.as_ref().map_err(String::clone).and_then(|secret| settings(secret.as_ref()));
    let (own, settings_problem) = own.map_or_else(|problem| ((None, 0), Some(problem)), |own| (own, None));
    let (source, source_problem) = source.map_or_else(|problem| (None, Some(problem)), |source| (source, None));
    let versions = reads
        .into_iter()
        .map(|(release, found)| match found {
            Ok(secret) => fill_in(release, secret.as_ref()),
            Err(problem) => HelmRelease { problem: Some(problem), ..release },
        })
        .collect();
    Ok(HelmDetails { versions, older, settings: own.0, settings_problem, hidden: own.1, source, source_problem })
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    manifest: String,
}

/// Group, kind, namespace and name of everything in the newest version.
pub async fn contents(client: &Client, namespace: &str, name: &str) -> Result<Vec<(String, String, String, String)>, String> {
    let api = Api::<Secret>::namespaced(client.clone(), namespace);
    let secrets = within("list Helm releases", GRANT, api.list_metadata(&ListParams::default().fields(SECRET_TYPE))).await?;
    let secrets: Vec<ObjectMeta> = secrets.items.into_iter().map(|secret| secret.metadata).collect();
    let Some((secret, _)) = latest_first(&secrets, name).into_iter().next() else { return Ok(Vec::new()) };
    let secret = within("read a Helm release", GRANT, api.get_opt(&secret)).await?;
    let record = read::<Manifest>(secret.as_ref())?;
    Ok(objects(&record.manifest)?.iter().map(|object| identity(object, namespace)).collect())
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/details.rs"]
mod tests;
