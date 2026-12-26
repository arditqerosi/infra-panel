//! What runs out on a date: domains, the certificates of open clusters, and the HTTPS
//! certificates of the sites a person listed. Told in time, once per step.

pub mod site;

use crate::cluster::service::SharedClusterManager;
use crate::db::DbPool;
use crate::dns::model::DnsProvider;
use crate::dns::service::DnsManager;
use crate::error::{map_err, CmdResult};
use crate::k8s::config;
use crate::k8s::watch::SharedWatchManager;
use crate::notify;
use chrono::{DateTime, Duration, Utc};
use futures::StreamExt;
use serde::Serialize;
use sqlx::FromRow;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::Mutex;
use uuid::Uuid;

const EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);
const DAYS_BEFORE: i64 = 14;

#[derive(Debug, Clone, Serialize)]
pub struct ExpiryItem {
    /// The same thing keeps its key from check to check.
    pub key: String,
    /// `domain`, `certificate` or `site`
    pub kind: String,
    pub name: String,
    /// The account or cluster it belongs to.
    pub place: String,
    pub expires: Option<String>,
    /// From this moment on it is worth a warning. `None` = it renews by itself.
    pub warn_from: Option<String>,
    pub error: Option<String>,
    /// `site` only.
    pub site_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExpiryList {
    pub at: Option<String>,
    pub items: Vec<ExpiryItem>,
}

pub type SharedExpiry = Arc<Mutex<ExpiryList>>;

#[derive(Debug, Clone, FromRow)]
struct Site {
    id: String,
    host: String,
    port: i64,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS watched_sites (
            id TEXT PRIMARY KEY,
            host TEXT NOT NULL,
            port INTEGER NOT NULL,
            UNIQUE (host, port)
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS expiry_told (
            key TEXT PRIMARY KEY,
            expires TEXT NOT NULL,
            step INTEGER NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

fn date(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text).ok().map(|at| at.with_timezone(&Utc))
}

/// 14 days before the end, or the last third of something that lives shorter than six weeks.
fn warn_from(from: Option<DateTime<Utc>>, expires: DateTime<Utc>) -> DateTime<Utc> {
    let window = Duration::days(DAYS_BEFORE);
    let window = from.map_or(window, |from| window.min((expires - from) / 3));
    expires - window
}

/// 0 = nothing to tell, 1 = soon, 2 = the last fifth of that time, 3 = over.
fn step(now: DateTime<Utc>, warn_from: DateTime<Utc>, expires: DateTime<Utc>) -> i64 {
    if now >= expires {
        3
    } else if now >= expires - (expires - warn_from) / 5 {
        2
    } else if now >= warn_from {
        1
    } else {
        0
    }
}

fn message(item: &ExpiryItem, now: DateTime<Utc>, expires: DateTime<Utc>) -> (String, String) {
    let what = match item.kind.as_str() {
        "domain" => "Domain",
        _ => "Certificate",
    };
    let hours = (expires - now).num_hours();
    let (title, when) = if now >= expires {
        (format!("{what} expired"), format!("on {}", expires.format("%d %b %Y")))
    } else if hours < 48 {
        (format!("{what} expires soon"), format!("in {hours} hours"))
    } else {
        (format!("{what} expires soon"), format!("in {} days", hours / 24))
    };
    (title, format!("{} ({}) {when}", item.name, item.place))
}

/// The messages that were not told yet. They count as told from here on.
pub(crate) async fn news(pool: &DbPool, items: &[ExpiryItem], now: DateTime<Utc>) -> Vec<(String, String)> {
    let mut messages = Vec::new();
    for item in items {
        let (Some(expires_text), Some(from)) = (&item.expires, item.warn_from.as_deref().and_then(date)) else {
            continue;
        };
        let Some(expires) = date(expires_text) else { continue };
        let step = step(now, from, expires);
        if step == 0 {
            continue;
        }
        let told: Option<(String, i64)> = sqlx::query_as("SELECT expires, step FROM expiry_told WHERE key = ?")
            .bind(&item.key)
            .fetch_optional(pool)
            .await
            .unwrap_or_default();
        // Another date means that it was renewed since.
        if told.is_some_and(|(at, told)| &at == expires_text && told >= step) {
            continue;
        }
        let saved = sqlx::query(
            "INSERT INTO expiry_told (key, expires, step) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET expires = excluded.expires, step = excluded.step",
        )
        .bind(&item.key)
        .bind(expires_text)
        .bind(step)
        .execute(pool)
        .await;
        // Without the record it would be told again every hour.
        if saved.is_ok() {
            messages.push(message(item, now, expires));
        }
    }
    messages
}

async fn in_time<T>(work: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(ANSWER_WITHIN, work)
        .await
        .unwrap_or_else(|_| Err(format!("No answer in {} s", ANSWER_WITHIN.as_secs())))
}

fn failed(kind: &str, key: String, name: &str, place: &str, error: String) -> ExpiryItem {
    ExpiryItem {
        key,
        kind: kind.to_string(),
        name: name.to_string(),
        place: place.to_string(),
        expires: None,
        warn_from: None,
        error: Some(error),
        site_id: None,
    }
}

async fn domains(pool: &DbPool) -> Vec<ExpiryItem> {
    let providers: Vec<DnsProvider> = sqlx::query_as("SELECT * FROM dns_providers ORDER BY name")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let mut items = Vec::new();
    for provider in providers {
        let list = in_time(async { DnsManager::driver(&provider.clone().unlock()?)?.list_domains().await }).await;
        match list {
            Err(e) => items.push(failed("domain", format!("dns:{}", provider.id), "Domains", &provider.name, e)),
            Ok(domains) => items.extend(domains.into_iter().filter(|d| d.expires.is_some()).map(|domain| {
                let renews = domain.renew_auto == Some(true);
                let expires = domain.expires.as_deref().and_then(date);
                ExpiryItem {
                    key: format!("domain:{}", domain.name),
                    kind: "domain".to_string(),
                    name: domain.name,
                    place: provider.name.clone(),
                    warn_from: expires.filter(|_| !renews).map(|at| warn_from(None, at).to_rfc3339()),
                    expires: expires.map(|at| at.to_rfc3339()),
                    error: None,
                    site_id: None,
                }
            })),
        }
    }
    items
}

/// Only of clusters that were opened in this run: a check must not connect to one by itself.
async fn certificates(clusters: &SharedClusterManager, watches: &SharedWatchManager) -> Vec<ExpiryItem> {
    let mut items = Vec::new();
    for (id, _) in watches.running().await {
        let Some(conn) = clusters.connected(&id).await else { continue };
        let namespaces = conn.cluster.namespace_list();
        let place = conn.cluster.name.clone();
        match in_time(config::certificates(&conn.client, namespaces.as_deref())).await {
            Err(e) => items.push(failed("certificate", format!("cluster:{id}"), "Certificates", &place, e)),
            Ok(list) => items.extend(list.into_iter().filter_map(|certificate| {
                let expires = date(certificate.not_after.as_deref()?)?;
                let from = certificate.not_before.as_deref().and_then(date);
                Some(ExpiryItem {
                    key: format!("certificate:{id}:{}/{}", certificate.namespace, certificate.name),
                    kind: "certificate".to_string(),
                    name: certificate.dns_names.first().cloned().unwrap_or(certificate.name),
                    place: place.clone(),
                    expires: Some(expires.to_rfc3339()),
                    warn_from: Some(warn_from(from, expires).to_rfc3339()),
                    error: None,
                    site_id: None,
                })
            })),
        }
    }
    items
}

async fn sites(pool: &DbPool) -> Vec<ExpiryItem> {
    let sites: Vec<Site> = sqlx::query_as("SELECT * FROM watched_sites ORDER BY host, port")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    futures::stream::iter(sites)
        .map(|site| async move {
            let name = if site.port == 443 { site.host.clone() } else { format!("{}:{}", site.host, site.port) };
            let key = format!("site:{name}");
            let mut item = match in_time(site::validity(&site.host, site.port as u16)).await {
                Err(e) => failed("site", key, &name, "HTTPS", e),
                Ok((from, expires)) => ExpiryItem {
                    key,
                    kind: "site".to_string(),
                    name,
                    place: "HTTPS".to_string(),
                    expires: Some(expires.to_rfc3339()),
                    warn_from: Some(warn_from(Some(from), expires).to_rfc3339()),
                    error: None,
                    site_id: None,
                },
            };
            item.site_id = Some(site.id);
            item
        })
        .buffered(6)
        .collect()
        .await
}

async fn check(pool: &DbPool, clusters: &SharedClusterManager, watches: &SharedWatchManager) -> ExpiryList {
    let (domains, certificates, sites) =
        tokio::join!(domains(pool), certificates(clusters, watches), sites(pool));
    let mut items = [domains, certificates, sites].concat();
    // What could not be checked first, then what ends first.
    items.sort_by(|a, b| a.expires.cmp(&b.expires).then_with(|| a.name.cmp(&b.name)));
    ExpiryList { at: Some(Utc::now().to_rfc3339()), items }
}

pub async fn watch(
    app: AppHandle,
    pool: DbPool,
    clusters: SharedClusterManager,
    watches: SharedWatchManager,
    expiry: SharedExpiry,
) {
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    loop {
        let list = check(&pool, &clusters, &watches).await;
        for (title, text) in news(&pool, &list.items, Utc::now()).await {
            notify::send(&app, &title, &text);
        }
        *expiry.lock().await = list;
        tokio::time::sleep(EVERY).await;
    }
}

/// `refresh` checks now; otherwise the last check answers, if there was one.
#[tauri::command]
pub async fn list_expiry(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, SharedWatchManager>,
    expiry: State<'_, SharedExpiry>,
    refresh: bool,
) -> CmdResult<ExpiryList> {
    if !refresh {
        let last = expiry.lock().await.clone();
        if last.at.is_some() {
            return Ok(last);
        }
    }
    let list = check(pool.inner(), clusters.inner(), watches.inner()).await;
    *expiry.lock().await = list.clone();
    Ok(list)
}

/// Takes what a person pastes: `example.com`, `example.com:8443`, `https://example.com/page`.
#[tauri::command]
pub async fn add_watched_site(pool: State<'_, DbPool>, address: String) -> CmdResult<()> {
    let (host, port) = site::parse_address(&address)?;
    sqlx::query("INSERT INTO watched_sites (id, host, port, path) VALUES (?, ?, ?, ?) ON CONFLICT(host, port) DO UPDATE SET path = excluded.path")
        .bind(Uuid::new_v4().to_string())
        .bind(host)
        .bind(port as i64)
        .bind(site::page(&address))
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    Ok(())
}

#[tauri::command]
pub async fn delete_watched_site(pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    sqlx::query("DELETE FROM watched_sites WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64) -> DateTime<Utc> {
        date("2026-01-01T00:00:00Z").unwrap() + Duration::days(day)
    }

    fn item(expires: DateTime<Utc>) -> ExpiryItem {
        ExpiryItem {
            key: "site:example.com".into(),
            kind: "site".into(),
            name: "example.com".into(),
            place: "HTTPS".into(),
            expires: Some(expires.to_rfc3339()),
            warn_from: Some(warn_from(None, expires).to_rfc3339()),
            error: None,
            site_id: None,
        }
    }

    #[test]
    fn a_short_lived_certificate_is_not_always_about_to_expire() {
        assert_eq!(warn_from(Some(at(0)), at(90)), at(76));
        assert_eq!(warn_from(Some(at(0)), at(6)), at(4));
        assert_eq!(warn_from(None, at(365)), at(351));
    }

    #[tokio::test]
    async fn each_step_is_told_once_until_the_date_changes() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        migrate(&pool).await.unwrap();
        let old = [item(at(100))];
        let mut told = Vec::new();
        for day in [50, 87, 88, 98, 99, 101, 102] {
            told.extend(news(&pool, &old, at(day)).await.into_iter().map(|(_, text)| (day, text)));
        }
        assert_eq!(
            told,
            vec![
                (87, "example.com (HTTPS) in 13 days".to_string()),
                (98, "example.com (HTTPS) in 2 days".to_string()),
                (101, "example.com (HTTPS) on 11 Apr 2026".to_string()),
            ]
        );
        let renewed = [item(at(190))];
        assert!(news(&pool, &renewed, at(102)).await.is_empty());
        assert_eq!(news(&pool, &renewed, at(180)).await.len(), 1);
    }
}
