//! Is there a newer version of what is installed?

use super::source::{notes, source_of, HelmSource};
use super::HelmRelease;
use crate::charts::model::ChartSource;
use crate::charts::versions::{is_large_jump, is_newer, parse};
use kube::Client;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Newest,
    Newer,
    /// Nobody noted where it came from.
    SourceNotKnown,
    /// Noted, but not among the sources of this app, so it is not asked.
    SourceNotListed,
    /// The source has no such chart (any more).
    ChartNotThere,
    /// The source did not answer, or the version is not a number. So it is not "newest".
    NotKnown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PackageNews {
    pub namespace: String,
    pub name: String,
    pub source: Option<HelmSource>,
    pub standing: Standing,
    pub newest: Option<String>,
    pub large_jump: bool,
    /// Its maker gave it up.
    pub deprecated: bool,
    /// Where to read about it.
    pub home: Option<String>,
    pub problem: Option<String>,
}

fn judge(release: &HelmRelease, noted: Result<Option<HelmSource>, String>, sources: &[ChartSource]) -> PackageNews {
    let news = |standing| PackageNews {
        namespace: release.namespace.clone(),
        name: release.name.clone(),
        source: None,
        standing,
        newest: None,
        large_jump: false,
        deprecated: false,
        home: None,
        problem: None,
    };
    let noted = match noted {
        Ok(Some(noted)) => noted,
        Ok(None) => return news(Standing::SourceNotKnown),
        Err(problem) => return PackageNews { problem: Some(problem), ..news(Standing::SourceNotKnown) },
    };
    let with = |standing| PackageNews { source: Some(noted.clone()), ..news(standing) };
    let Some(source) = sources.iter().find(|source| source.address == noted.source) else {
        return with(Standing::SourceNotListed);
    };
    let Some(chart) = source.charts().into_iter().find(|chart| chart.name == noted.chart) else {
        let standing = if source.error.is_some() { Standing::NotKnown } else { Standing::ChartNotThere };
        return PackageNews { problem: source.error.clone(), ..with(standing) };
    };
    let newest = chart.versions.first().map(|one| one.version.clone()).unwrap_or_default();
    let installed = release.chart_version.as_deref().unwrap_or_default();
    let standing = if is_newer(installed, &newest) {
        Standing::Newer
    } else if source.error.is_some() || parse(installed).is_none() {
        Standing::NotKnown
    } else {
        Standing::Newest
    };
    PackageNews {
        large_jump: standing == Standing::Newer && is_large_jump(installed, &newest),
        newest: Some(newest),
        deprecated: chart.deprecated,
        home: chart.home.filter(|home| home.starts_with("https://")),
        problem: source.error.clone(),
        ..with(standing)
    }
}

pub async fn news(client: &Client, namespaces: Option<&[String]>, releases: &[HelmRelease], sources: &[ChartSource]) -> Result<Vec<PackageNews>, String> {
    let notes = notes(client, namespaces).await?;
    Ok(releases.iter().map(|release| judge(release, source_of(notes.get(&release.namespace), &release.name), sources)).collect())
}

#[cfg(test)]
#[path = "../../../tests/unit/k8s/helm/news.rs"]
mod tests;
