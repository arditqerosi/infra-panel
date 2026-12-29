//! All packages of a cluster in one file, to install them again on another one. What is in their
//! volumes and databases is not part of it.

use super::change::{self, Wanted};
use super::hide::{self, HIDDEN};
use super::source::{notes, source_of, HelmSource};
use super::{latest, latest_first, list, read, AT_ONCE, GRANT, SECRET_TYPE};
use crate::charts;
use crate::cluster::service::ClusterConn;
use crate::db::DbPool;
use crate::k8s::rights::within;
use futures::{stream, FutureExt, StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Secret;
use kube::api::ListParams;
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub namespace: String,
    pub name: String,
    pub chart: String,
    pub version: String,
    pub source: Option<HelmSource>,
    pub settings: Value,
    /// When it was installed first. Packages that others need were there before them.
    pub since: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct File {
    /// So that another file is not taken for one of these.
    pub helm_packages: u32,
    pub packages: Vec<Saved>,
}

/// A line for the window, which never gets the passwords.
#[derive(Debug, PartialEq, Serialize)]
pub struct SavedView {
    pub namespace: String,
    pub name: String,
    pub chart: String,
    pub version: String,
    pub source: Option<HelmSource>,
    /// Its source is among those of this app.
    pub source_listed: bool,
    /// The file has no passwords, and this package needs some.
    pub needs_passwords: bool,
    /// The version that is here already.
    pub here: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Opened {
    pub id: String,
    pub packages: Vec<SavedView>,
}

#[derive(Deserialize)]
struct Record {
    config: Option<Value>,
    info: Info,
}

#[derive(Deserialize)]
struct Info {
    first_deployed: Option<String>,
}

fn opened() -> &'static Mutex<HashMap<String, Vec<Saved>>> {
    static OPENED: OnceLock<Mutex<HashMap<String, Vec<Saved>>>> = OnceLock::new();
    OPENED.get_or_init(Default::default)
}

fn in_order(mut packages: Vec<Saved>) -> Vec<Saved> {
    let time = |one: &Saved| one.since.as_deref().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
    // One without a time goes last.
    packages.sort_by_key(|one| (time(one).is_none(), time(one)));
    packages
}

/// Without `passwords` they are replaced by a placeholder. A package that is not whole is an error:
/// a file that lacks one would be noticed only when it is needed.
pub async fn collect(client: &Client, namespaces: Option<&[String]>, passwords: bool) -> Result<File, String> {
    let api = Api::<Secret>::all(client.clone());
    let secrets = within("list Helm releases", GRANT, api.list_metadata(&ListParams::default().fields(SECRET_TYPE))).await?;
    let secrets: Vec<_> = secrets.items.into_iter().map(|secret| secret.metadata).collect();
    let notes = notes(client, namespaces).await?;
    let (secrets, notes) = (&secrets, &notes);
    let reads = latest(secrets, namespaces).into_iter().filter(|(_, release)| release.state != "uninstalled").map(|(newest, release)| async move {
        // After a failed change the version that runs is an older one.
        let of_namespace: Vec<_> = secrets.iter().filter(|one| one.namespace.as_ref() == Some(&release.namespace)).cloned().collect();
        let runs = latest_first(&of_namespace, &release.name).into_iter().find(|(_, version)| version.state == "deployed");
        let (secret, release) = runs.unwrap_or((newest, release));
        let title = format!("{}/{}", release.namespace, release.name);
        let api = Api::<Secret>::namespaced(client.clone(), &release.namespace);
        let secret = within("read a Helm release", GRANT, api.get_opt(&secret)).await?;
        let release = super::fill_in(release, secret.as_ref());
        let record: Record = read(secret.as_ref()).map_err(|e| format!("{title}: {e}"))?;
        let (Some(chart), Some(version)) = (release.chart, release.chart_version) else {
            return Err(format!("{title}: its chart is not known"));
        };
        let settings = record.config.filter(Value::is_object).unwrap_or_else(|| Value::Object(Default::default()));
        Ok(Saved {
            source: source_of(notes.get(&release.namespace), &release.name).unwrap_or_default(),
            settings: if passwords { settings } else { hide::settings(settings).0 },
            since: record.info.first_deployed,
            namespace: release.namespace,
            name: release.name,
            chart,
            version,
        })
    }.boxed());
    let packages: Vec<Saved> = stream::iter(reads.collect::<Vec<_>>()).buffered(AT_ONCE).try_collect().await?;
    if packages.is_empty() {
        return Err("Helm installed nothing here, so there is nothing to save".to_string());
    }
    Ok(File { helm_packages: 1, packages: in_order(packages) })
}

fn has_placeholder(value: &Value) -> bool {
    match value {
        Value::String(text) => text == HIDDEN,
        Value::Array(items) => items.iter().any(has_placeholder),
        Value::Object(map) => map.values().any(has_placeholder),
        _ => false,
    }
}

/// Keeps the file's content here and gives the window a list without passwords.
pub async fn open(pool: &DbPool, conn: &ClusterConn, file: File) -> Result<Opened, String> {
    if file.helm_packages != 1 {
        return Err("This file is from a newer version of the app".to_string());
    }
    let sources = charts::repository::list(pool).await?;
    let here = list(&conn.client, conn.cluster.namespace_list().as_deref()).await?;
    let packages = file.packages.iter().map(|one| SavedView {
        namespace: one.namespace.clone(),
        name: one.name.clone(),
        chart: one.chart.clone(),
        version: one.version.clone(),
        source_listed: one.source.as_ref().is_some_and(|source| sources.iter().any(|known| known.address == source.source)),
        source: one.source.clone(),
        needs_passwords: has_placeholder(&one.settings),
        here: here.iter().find(|release| release.namespace == one.namespace && release.name == one.name).map(|release| release.chart_version.clone().unwrap_or_default()),
    });
    let packages = packages.collect();
    let id = uuid::Uuid::new_v4().to_string();
    let mut all = opened().lock().map_err(|e| e.to_string())?;
    // One file at a time: passwords of an older one need not stay in memory.
    all.clear();
    all.insert(id.clone(), file.packages);
    Ok(Opened { id, packages })
}

pub fn close() {
    if let Ok(mut all) = opened().lock() {
        all.clear();
    }
}

pub fn wanted(id: &str, index: usize) -> Result<Wanted, String> {
    let all = opened().lock().map_err(|e| e.to_string())?;
    let one = all.get(id).and_then(|packages| packages.get(index)).ok_or("Open the file again")?;
    Ok(Wanted {
        namespace: one.namespace.clone(),
        name: one.name.clone(),
        source: one.source.clone().ok_or_else(|| format!("The file does not say where {} came from", one.name))?,
        version: one.version.clone(),
        settings: super::yaml::write(&one.settings)?,
        overwrite: false,
        install: true,
    })
}

/// Installs one package of the file. One that is here already is never touched.
pub async fn install(pool: &DbPool, conn: &ClusterConn, wanted: &Wanted) -> Result<String, String> {
    let preview = change::preview(pool, conn, wanted).await?;
    if let Some(taken) = preview.changes.iter().find(|one| one.foreign) {
        return Err(format!("{} {}: {}", taken.kind, taken.name, taken.conflict.as_deref().unwrap_or_default()));
    }
    change::apply(pool, conn, wanted, "Installed again from a file", 0, &preview.digest).await
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/saved.rs"]
mod tests;
