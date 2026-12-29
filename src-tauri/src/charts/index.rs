//! `index.yaml` of a chart repository.

use super::model::{text, Chart, ChartVersion};
use super::versions::{is_stable, newest_first};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Enough to go back a while, and a list of everything can have thousands.
pub const MAX_VERSIONS: usize = 40;

#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    entries: BTreeMap<String, Vec<serde_norway::Value>>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default, deserialize_with = "text")]
    version: Option<String>,
    #[serde(default, rename = "appVersion", deserialize_with = "text")]
    app_version: Option<String>,
    #[serde(default, deserialize_with = "text")]
    created: Option<String>,
    #[serde(default, deserialize_with = "text")]
    description: Option<String>,
    #[serde(default, deserialize_with = "text")]
    home: Option<String>,
    #[serde(default, deserialize_with = "text")]
    digest: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "text")]
    kind: Option<String>,
    deprecated: Option<bool>,
    #[serde(default)]
    urls: Vec<String>,
}

/// One wrong entry does not hide the others.
fn chart(name: String, entries: Vec<serde_norway::Value>) -> Option<Chart> {
    let mut entries: Vec<(String, Entry)> = entries
        .into_iter()
        .filter_map(|entry| serde_norway::from_value::<Entry>(entry).ok())
        // A library only helps to write other charts.
        .filter(|entry| entry.kind.as_deref() != Some("library"))
        .filter_map(|entry| Some((entry.version.clone().filter(|version| is_stable(version))?, entry)))
        .collect();
    entries.sort_by(|a, b| newest_first(&a.0, &b.0));
    entries.truncate(MAX_VERSIONS);
    let newest = &entries.first()?.1;
    Some(Chart {
        name,
        about: newest.description.clone(),
        home: newest.home.clone(),
        deprecated: newest.deprecated.unwrap_or_default(),
        versions: entries
            .into_iter()
            .map(|(version, entry)| ChartVersion {
                version,
                app_version: entry.app_version,
                created: entry.created,
                url: entry.urls.into_iter().next(),
                digest: entry.digest,
            })
            .collect(),
    })
}

pub fn read(yaml: &[u8]) -> Result<Vec<Chart>, String> {
    let index: Index = serde_norway::from_slice(yaml).map_err(|_| "Its index.yaml is not the list of a chart repository")?;
    let charts: Vec<Chart> = index.entries.into_iter().filter_map(|(name, entries)| chart(name, entries)).collect();
    if charts.is_empty() {
        return Err("It lists no charts".to_string());
    }
    Ok(charts)
}

#[cfg(test)]
#[path = "../../tests/unit/charts/index.rs"]
mod tests;
