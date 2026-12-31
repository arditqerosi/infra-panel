//! Installed Helm releases. Helm keeps each revision in a Secret that also holds the values and
//! manifests, passwords included. What leaves this module: the fields of `HelmRelease`, and the
//! settings after `hide` took out what looks like a password. No error repeats what was read.

mod change;
mod commands;
mod compare;
mod details;
mod hide;
mod install;
mod news;
mod password;
mod program;
mod saved;
mod settings;
mod source;
mod waiting;
mod yaml;

pub use commands::*;
pub use compare::objects;
pub use details::*;

use crate::k8s::rights::{shown, within};
use base64::{engine::general_purpose::STANDARD, Engine};
use flate2::read::GzDecoder;
use futures::{stream, StreamExt};
use k8s_openapi::api::core::v1::Secret;
use kube::api::ListParams;
use kube::core::ObjectMeta;
use kube::{Api, Client};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;

const SECRET_TYPE: &str = "type=helm.sh/release.v1";
const GRANT: &str = "Helm keeps its releases in Secrets. To allow it, bind the optional role infra-panel-helm-reader, and read its comment in deploy/panel-rbac.yaml first.";
const GZIP: [u8; 3] = [0x1f, 0x8b, 0x08];
/// A Secret holds 1 MiB at most, but that can unpack to a thousand times as much.
const MAX_UNPACKED: u64 = 32 << 20;
const AT_ONCE: usize = 4;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct HelmRelease {
    pub namespace: String,
    pub name: String,
    pub revision: i64,
    /// Helm's own word: `deployed`, `failed`, `pending-upgrade`, …
    pub state: String,
    pub chart: Option<String>,
    pub chart_version: Option<String>,
    pub app_version: Option<String>,
    pub updated: Option<String>,
    /// What the chart is, in the words of its maker.
    pub about: Option<String>,
    /// What Helm, or the person who made this version, wrote about it.
    pub description: Option<String>,
    /// Why the chart is not known.
    pub problem: Option<String>,
}

/// The part of Helm's record that is read. Everything else is skipped by the parser.
#[derive(Deserialize)]
struct Record {
    chart: Chart,
    info: Info,
}

#[derive(Deserialize)]
struct Chart {
    metadata: ChartMetadata,
}

#[derive(Deserialize)]
struct ChartMetadata {
    name: String,
    version: String,
    #[serde(rename = "appVersion")]
    app_version: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct Info {
    status: String,
    last_deployed: Option<String>,
    description: Option<String>,
}

/// The errors are fixed texts: those of the parsers can quote the content.
fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T, String> {
    let packed = STANDARD.decode(data).map_err(|_| "Its record is not valid base64")?;
    // Old versions of Helm did not compress.
    let text = if packed.starts_with(&GZIP) {
        let mut text = Vec::new();
        GzDecoder::new(packed.as_slice())
            .take(MAX_UNPACKED + 1)
            .read_to_end(&mut text)
            .map_err(|_| "Its record cannot be unpacked")?;
        text
    } else {
        packed
    };
    if text.len() as u64 > MAX_UNPACKED {
        return Err(format!("Its record is larger than {} MiB", MAX_UNPACKED >> 20));
    }
    serde_json::from_slice(&text).map_err(|_| "Its record is not in a form this app knows".to_string())
}

/// What the Secret's labels say, or else its name: `sh.helm.release.v1.<release>.v<revision>`.
fn from_labels(metadata: &ObjectMeta) -> HelmRelease {
    let label = |key: &str| metadata.labels.as_ref().and_then(|l| l.get(key)).cloned();
    let secret = metadata.name.as_deref().unwrap_or_default();
    let (name, revision) = secret.trim_start_matches("sh.helm.release.v1.").rsplit_once(".v").unwrap_or((secret, ""));
    HelmRelease {
        namespace: metadata.namespace.clone().unwrap_or_default(),
        name: label("name").unwrap_or_else(|| name.to_string()),
        revision: label("version").as_deref().unwrap_or(revision).parse().unwrap_or_default(),
        state: label("status").unwrap_or_else(|| "unknown".to_string()),
        ..Default::default()
    }
}

/// The newest revision of each release, with the name of its Secret.
fn latest(secrets: &[ObjectMeta], namespaces: Option<&[String]>) -> Vec<(String, HelmRelease)> {
    let mut newest: BTreeMap<(String, String), (String, HelmRelease)> = BTreeMap::new();
    for metadata in secrets.iter().filter(|m| shown(namespaces, m.namespace.as_deref())) {
        let release = from_labels(metadata);
        let id = (release.namespace.clone(), release.name.clone());
        if newest.get(&id).is_none_or(|(_, known)| known.revision < release.revision) {
            newest.insert(id, (metadata.name.clone().unwrap_or_default(), release));
        }
    }
    newest.into_values().collect()
}

/// All versions of one release, with the names of their Secrets.
fn latest_first(secrets: &[ObjectMeta], name: &str) -> Vec<(String, HelmRelease)> {
    let mut versions: Vec<_> = secrets
        .iter()
        .map(|metadata| (metadata.name.clone().unwrap_or_default(), from_labels(metadata)))
        .filter(|(_, release)| release.name == name)
        .collect();
    versions.sort_by_key(|(_, release)| std::cmp::Reverse(release.revision));
    versions
}

fn read<T: DeserializeOwned>(secret: Option<&Secret>) -> Result<T, String> {
    let data = secret.and_then(|s| s.data.as_ref()).and_then(|data| data.get("release"));
    decode(&data.ok_or("Its Secret holds no release")?.0)
}

/// The cluster's sentence only: the rest of the error can quote what was sent.
fn program_error(error: kube::Error) -> String {
    match error {
        kube::Error::Api(status) => hide::text(status.message.clone()),
        _ => "The cluster did not answer".to_string(),
    }
}

fn fill_in(release: HelmRelease, secret: Option<&Secret>) -> HelmRelease {
    match read(secret) {
        Ok(Record { chart: Chart { metadata }, info }) => HelmRelease {
            chart: Some(metadata.name),
            chart_version: Some(metadata.version),
            app_version: metadata.app_version.filter(|v| !v.is_empty()),
            state: info.status,
            updated: info.last_deployed.filter(|at| !at.is_empty()),
            about: metadata.description.filter(|text| !text.is_empty()),
            description: info.description.filter(|text| !text.is_empty()).map(hide::text),
            ..release
        },
        Err(problem) => HelmRelease { problem: Some(problem), ..release },
    }
}

/// Lists only names and labels, and then reads the one Secret per release that is needed.
pub async fn list(client: &Client, namespaces: Option<&[String]>) -> Result<Vec<HelmRelease>, String> {
    let api = Api::<Secret>::all(client.clone());
    let params = ListParams::default().fields(SECRET_TYPE);
    let secrets = within("list Helm releases", GRANT, api.list_metadata(&params)).await?;
    let secrets: Vec<ObjectMeta> = secrets.items.into_iter().map(|s| s.metadata).collect();
    let reads = latest(&secrets, namespaces).into_iter().map(|(secret, release)| async move {
        let api = Api::<Secret>::namespaced(client.clone(), &release.namespace);
        match within("read a Helm release", GRANT, api.get_opt(&secret)).await {
            Ok(found) => fill_in(release, found.as_ref()),
            Err(problem) => HelmRelease { problem: Some(problem), ..release },
        }
    });
    Ok(stream::iter(reads).buffered(AT_ONCE).collect().await)
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/helm.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "../../tests/feature/k8s/helm_change.rs"]
mod live_tests;
