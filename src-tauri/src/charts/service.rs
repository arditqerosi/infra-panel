use super::fetch::{self, Login};
use super::model::{Chart, ChartSource, ChartVersion, ChartView, SourceView};
use super::repository;
use crate::db::DbPool;
use crate::secrets;
use chrono::{DateTime, Duration, Utc};

pub fn account(id: &str) -> String {
    format!("chart-source:{id}:password")
}

fn login(source: &ChartSource) -> Result<Option<Login>, String> {
    let Some(username) = source.username.clone() else { return Ok(None) };
    let password = secrets::get_string(&account(&source.id))?.ok_or("Its password is not in the keychain. Remove the source and add it again.")?;
    Ok(Some(Login { username, password }))
}

fn before(at: Option<&str>, ago: Duration) -> bool {
    at.and_then(|at| DateTime::parse_from_rfc3339(at).ok()).is_none_or(|at| Utc::now().signed_duration_since(at) > ago)
}

/// Once a day is enough. One that did not answer is tried again soon.
fn is_due(source: &ChartSource) -> bool {
    before(source.tried_at.as_deref(), if source.error.is_some() { Duration::minutes(10) } else { Duration::days(1) })
}

pub fn view(source: ChartSource) -> SourceView {
    let charts = source.charts();
    // Some lists write the time of the list, not of the chart, into every line: then this is too new.
    let newest_at = charts
        .iter()
        .flat_map(|chart| &chart.versions)
        .filter_map(|version| DateTime::parse_from_rfc3339(version.created.as_deref()?).ok())
        .max();
    SourceView {
        quiet: newest_at.is_some_and(|at| Utc::now().signed_duration_since(at) > Duration::days(365)),
        newest_at: newest_at.map(|at| at.to_rfc3339()),
        charts: charts
            .into_iter()
            .filter_map(|chart| {
                let newest = chart.versions.into_iter().next()?;
                Some(ChartView { name: chart.name, about: chart.about, home: chart.home, deprecated: chart.deprecated, newest })
            })
            .collect(),
        id: source.id,
        address: source.address,
        username: source.username,
        looked_at: source.looked_at,
        error: source.error,
    }
}

/// Asks the sources that were not asked for a day, or all of them.
pub async fn refresh(pool: &DbPool, all: bool) -> Result<Vec<ChartSource>, String> {
    let sources = repository::list(pool).await?;
    let looks = sources.iter().filter(|source| all || is_due(source)).map(|source| async move {
        let found = match login(source) {
            Ok(login) => fetch::look_up(&source.address, login.as_ref()).await,
            Err(e) => Err(e),
        };
        repository::looked(pool, &source.id, &found).await
    });
    for saved in futures::future::join_all(looks).await {
        saved?;
    }
    repository::list(pool).await
}

/// Only a source that answers is added.
pub async fn add(pool: &DbPool, address: &str, username: &str, password: &str) -> Result<(), String> {
    let address = fetch::clean_address(address)?;
    if repository::find(pool, &address).await?.is_some() {
        return Err("This source is already in the list".to_string());
    }
    let username = Some(username.trim()).filter(|name| !name.is_empty());
    let login = match (username, password.is_empty()) {
        (Some(username), false) => Some(Login { username: username.to_string(), password: password.to_string() }),
        (None, true) => None,
        _ => return Err("A sign-in needs a user name and a password".to_string()),
    };
    let found = fetch::look_up(&address, login.as_ref()).await?;
    let id = uuid::Uuid::new_v4().to_string();
    if let Some(login) = &login {
        secrets::set(&account(&id), login.password.as_bytes())?;
    }
    let saved = async {
        repository::insert(pool, &id, &address, username).await?;
        repository::looked(pool, &id, &Ok(found)).await
    }
    .await;
    if saved.is_err() && login.is_some() {
        let _ = secrets::delete(&account(&id));
    }
    saved
}

pub async fn remove(pool: &DbPool, id: &str) -> Result<(), String> {
    repository::delete(pool, id).await?;
    secrets::delete(&account(id))
}

async fn listed(pool: &DbPool, address: &str) -> Result<ChartSource, String> {
    repository::find(pool, address).await?.ok_or_else(|| format!("{address} is not in your chart sources. Add it first."))
}

pub async fn chart(pool: &DbPool, address: &str, name: &str) -> Result<Chart, String> {
    let source = listed(pool, address).await?;
    source.charts().into_iter().find(|chart| chart.name == name).ok_or_else(|| format!("{address} has no chart {name}"))
}

pub async fn download(pool: &DbPool, address: &str, name: &str, version: &str) -> Result<Vec<u8>, String> {
    let source = listed(pool, address).await?;
    let chart = chart(pool, address, name).await?;
    let version: &ChartVersion = chart.versions.iter().find(|one| one.version == version).ok_or_else(|| format!("{address} has no version {version} of {name}"))?;
    fetch::download(&source.address, login(&source)?.as_ref(), version).await
}

#[cfg(test)]
#[path = "../../tests/unit/charts/service.rs"]
mod tests;
