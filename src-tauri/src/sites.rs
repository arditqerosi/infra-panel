//! Whether the watched websites answer, how fast, and with which code. The list is the one whose
//! certificates `expiry` reads.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::health::Tracker;
use crate::monitoring::Series;
use crate::notify;
use chrono::Utc;
use futures::StreamExt;
use serde::Serialize;
use sqlx::FromRow;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};

const EVERY: Duration = Duration::from_secs(60);
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;
const DAY: i64 = 24 * 60 * 60;
const CHART_STRETCH: i64 = 5 * 60;

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query("ALTER TABLE watched_sites ADD COLUMN path TEXT NOT NULL DEFAULT '/'").execute(pool).await.ok();
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS site_checks (
            site_id TEXT NOT NULL REFERENCES watched_sites(id) ON DELETE CASCADE,
            at INTEGER NOT NULL,
            up INTEGER NOT NULL,
            status INTEGER,
            ms INTEGER,
            error TEXT,
            PRIMARY KEY (site_id, at)
        ) WITHOUT ROWID",
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
struct Site {
    id: String,
    host: String,
    port: i64,
    path: String,
}

impl Site {
    fn address(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let port = if self.port == 443 { String::new() } else { format!(":{}", self.port) };
        format!("{host}{port}{}", if self.path == "/" { "" } else { &self.path })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, FromRow)]
pub struct Check {
    pub at: i64,
    pub up: bool,
    pub status: Option<i64>,
    /// Until the answer began.
    pub ms: Option<i64>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SiteState {
    pub id: String,
    pub address: String,
    pub last: Option<Check>,
    /// Percent of the checks that were answered; `None` = not checked in that time.
    pub up_day: Option<f64>,
    pub up_month: Option<f64>,
    /// Milliseconds over the last day.
    pub speed: Series,
}

/// A page behind a sign-in answers 401 or 403, and works.
fn is_up(status: u16) -> bool {
    status < 500 && !matches!(status, 404 | 410)
}

/// The innermost reason: the outer ones only say that the request failed.
fn reason(error: reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("No answer in {} s", ANSWER_WITHIN.as_secs());
    }
    let mut source: &dyn std::error::Error = &error;
    while let Some(inner) = source.source() {
        source = inner;
    }
    source.to_string()
}

async fn check(client: &reqwest::Client, url: &str) -> Check {
    let start = Instant::now();
    let at = Utc::now().timestamp();
    match client.get(url).send().await {
        Ok(answer) => {
            let status = answer.status();
            let up = is_up(status.as_u16());
            Check {
                at,
                up,
                status: Some(status.as_u16().into()),
                ms: Some(start.elapsed().as_millis() as i64),
                error: (!up).then(|| format!("It answers {status}")),
            }
        }
        Err(e) => Check { at, up: false, status: None, ms: None, error: Some(reason(e)) },
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().timeout(ANSWER_WITHIN).user_agent("deployment-uptime-check").build().map_err(map_err)
}

async fn all(pool: &DbPool) -> Vec<Site> {
    sqlx::query_as("SELECT id, host, port, path FROM watched_sites ORDER BY host, port").fetch_all(pool).await.unwrap_or_default()
}

/// Nothing answers at all: that is this computer's connection and not the sites.
fn is_offline(checks: &[(Site, Check)]) -> bool {
    checks.len() > 1 && checks.iter().all(|(_, check)| check.status.is_none())
}

async fn look(pool: &DbPool, client: &reqwest::Client) -> Vec<(Site, Check)> {
    let checks: Vec<(Site, Check)> = futures::stream::iter(all(pool).await)
        .map(|site| async move {
            let check = check(client, &format!("https://{}", site.address())).await;
            (site, check)
        })
        .buffer_unordered(6)
        .collect()
        .await;
    if is_offline(&checks) {
        return Vec::new();
    }
    for (site, check) in &checks {
        let _ = sqlx::query("INSERT OR REPLACE INTO site_checks (site_id, at, up, status, ms, error) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&site.id)
            .bind(check.at)
            .bind(check.up)
            .bind(check.status)
            .bind(check.ms)
            .bind(&check.error)
            .execute(pool)
            .await;
    }
    checks
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    let Ok(client) = client() else { return };
    let mut tracker = Tracker::default();
    loop {
        tokio::time::sleep(EVERY).await;
        let checks = look(&pool, &client).await;
        if !checks.is_empty() {
            let problems = checks
                .iter()
                .filter(|(_, check)| !check.up)
                .map(|(site, check)| (site.id.clone(), format!("{}: {}", site.address(), check.error.clone().unwrap_or_default())))
                .collect();
            for text in tracker.news(&problems) {
                notify::send(&app, "Website in trouble", &text);
            }
        }
        let _ = sqlx::query("DELETE FROM site_checks WHERE at < ?").bind(Utc::now().timestamp() - KEEP_SECONDS).execute(&pool).await;
    }
}

async fn states(pool: &DbPool, now: i64) -> Result<Vec<SiteState>, String> {
    let mut states = Vec::new();
    for site in all(pool).await {
        let last = sqlx::query_as("SELECT at, up, status, ms, error FROM site_checks WHERE site_id = ? ORDER BY at DESC LIMIT 1")
            .bind(&site.id)
            .fetch_optional(pool)
            .await
            .map_err(map_err)?;
        let (up_day, up_month) = sqlx::query_as("SELECT AVG(CASE WHEN at >= ?1 THEN up END) * 100.0, AVG(up) * 100.0 FROM site_checks WHERE site_id = ?2")
            .bind(now - DAY)
            .bind(&site.id)
            .fetch_one(pool)
            .await
            .map_err(map_err)?;
        let speed: Vec<(i64, f64)> = sqlx::query_as(
            "SELECT at / ?1 * ?1, AVG(ms) FROM site_checks WHERE site_id = ?2 AND at >= ?3 AND ms IS NOT NULL GROUP BY 1 ORDER BY 1",
        )
        .bind(CHART_STRETCH)
        .bind(&site.id)
        .bind(now - DAY)
        .fetch_all(pool)
        .await
        .map_err(map_err)?;
        let address = site.address();
        states.push(SiteState {
            speed: Series {
                labels: BTreeMap::from([("name".to_string(), address.clone())]),
                // The charts count time in seconds.
                points: speed.into_iter().map(|(at, ms)| (at as f64, ms / 1000.0)).collect(),
            },
            id: site.id,
            address,
            last,
            up_day,
            up_month,
        });
    }
    Ok(states)
}

/// `refresh` checks now and does not wait for the next round.
#[tauri::command]
pub async fn list_sites(pool: State<'_, DbPool>, refresh: bool) -> CmdResult<Vec<SiteState>> {
    if refresh && look(pool.inner(), &client()?).await.is_empty() && !all(pool.inner()).await.is_empty() {
        return Err("No website answers. Check this computer's connection.".to_string());
    }
    states(pool.inner(), Utc::now().timestamp()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_behind_a_sign_in_is_up() {
        assert!([200, 204, 301, 401, 403, 429].into_iter().all(is_up));
        assert!(![404, 410, 500, 502, 503].into_iter().any(is_up));
    }

    #[tokio::test]
    async fn counts_how_often_a_site_answered() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO watched_sites (id, host, port, path) VALUES ('w', 'example.com', 8443, '/health')").execute(&pool).await.unwrap();
        let now = 1_800_000_000;
        assert_eq!(states(&pool, now).await.unwrap()[0].up_day, None);
        for (at, up, ms) in [(now - 60, true, Some(100)), (now - 120, false, None), (now - 2 * DAY, false, None), (now - 3 * DAY, false, None)] {
            sqlx::query("INSERT INTO site_checks (site_id, at, up, ms) VALUES ('w', ?, ?, ?)").bind(at).bind(up).bind(ms).execute(&pool).await.unwrap();
        }
        let state = states(&pool, now).await.unwrap().remove(0);
        assert_eq!(state.address, "example.com:8443/health");
        assert_eq!((state.up_day, state.up_month), (Some(50.0), Some(25.0)));
        assert!(state.last.unwrap().up);
        assert_eq!(state.speed.points.iter().map(|p| p.1).collect::<Vec<_>>(), vec![0.1]);
    }
}
