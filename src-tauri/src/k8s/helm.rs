//! Installed Helm releases. Helm keeps each revision in a Secret that also holds the values and
//! manifests, passwords included. Only the fields of `HelmRelease` leave this file, and no error
//! repeats what was read.

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::rights::{shown, within};
use base64::{engine::general_purpose::STANDARD, Engine};
use flate2::read::GzDecoder;
use futures::{stream, StreamExt};
use k8s_openapi::api::core::v1::Secret;
use kube::api::ListParams;
use kube::core::ObjectMeta;
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use tauri::State;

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
}

#[derive(Deserialize)]
struct Info {
    status: String,
    last_deployed: Option<String>,
}

/// The errors are fixed texts: those of the parsers can quote the content.
fn decode(data: &[u8]) -> Result<Record, String> {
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

fn fill_in(release: HelmRelease, secret: Option<Secret>) -> HelmRelease {
    let data = secret.and_then(|s| s.data).and_then(|mut data| data.remove("release"));
    let record = data.ok_or_else(|| "Its Secret holds no release".to_string()).and_then(|data| decode(&data.0));
    match record {
        Ok(Record { chart: Chart { metadata }, info }) => HelmRelease {
            chart: Some(metadata.name),
            chart_version: Some(metadata.version),
            app_version: metadata.app_version.filter(|v| !v.is_empty()),
            state: info.status,
            updated: info.last_deployed.filter(|at| !at.is_empty()),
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
            Ok(found) => fill_in(release, found),
            Err(problem) => HelmRelease { problem: Some(problem), ..release },
        }
    });
    Ok(stream::iter(reads).buffered(AT_ONCE).collect().await)
}

#[tauri::command]
pub async fn list_helm_releases(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Vec<HelmRelease>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    list(&conn.client, conn.cluster.namespace_list().as_deref()).await
}

#[cfg(test)]
#[path = "../../tests/unit/k8s/helm.rs"]
pub(crate) mod tests;
