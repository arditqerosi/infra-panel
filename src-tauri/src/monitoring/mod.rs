//! Reads what the cluster's own monitoring already keeps: Prometheus for history, Alertmanager
//! for alerts, a Sentry-compatible tracker for application errors. The panel stores none of it.

use crate::audit;
use crate::cluster::service::{ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::http::{self, encode};
use crate::k8s::portforward::ServiceRef;
use crate::profile::{self, model::Monitoring};
use crate::secrets;
use chrono::{Duration, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use tauri::State;

#[derive(Debug, Serialize, PartialEq)]
pub struct Series {
    pub labels: BTreeMap<String, String>,
    /// `[unix seconds, value]`
    pub points: Vec<(f64, f64)>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Alert {
    pub fingerprint: String,
    pub name: String,
    pub severity: String,
    /// `active`, `suppressed` (silenced or inhibited) or `unprocessed`
    pub state: String,
    pub summary: String,
    pub description: String,
    pub labels: BTreeMap<String, String>,
    pub starts_at: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ErrorIssue {
    pub id: String,
    pub title: String,
    pub culprit: String,
    pub level: String,
    pub count: u64,
    pub first_seen: String,
    pub last_seen: String,
    pub project: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ErrorPage {
    pub issues: Vec<ErrorIssue>,
    /// Cursors for `list_errors`; `None` = no such page.
    pub next: Option<String>,
    pub previous: Option<String>,
}

const ERRORS_PER_PAGE: u32 = 25;

/// The cursor of the `rel` page in a Sentry-style `Link` header, when that page has rows:
/// `<url>; rel="next"; results="true"; cursor="abc"`.
pub fn link_cursor(link: &str, rel: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let has = |text: &str| part.contains(text);
        if !has(&format!("rel=\"{rel}\"")) || !has("results=\"true\"") {
            return None;
        }
        let cursor = part.split("cursor=\"").nth(1)?.split('"').next()?;
        (!cursor.is_empty()).then(|| cursor.to_string())
    })
}

/// The tracker's query for unresolved issues matching what was typed.
///
/// Free text alone is a whole-word search there: "stoc" finds nothing. With a `*` in it the
/// tracker also matches the text anywhere in the title, which is what typing into a search box
/// means. `:` and `"` would be read as a filter (`tag:value`) or a quoted phrase, so they go.
pub fn issue_query(search: &str) -> String {
    let text = search.replace([':', '"', '*'], " ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        "is:unresolved".to_string()
    } else {
        format!("is:unresolved {text}*")
    }
}

fn errors_account(cluster_id: &str) -> String {
    format!("cluster:{cluster_id}:errors-token")
}

async fn monitoring(pool: &DbPool, conn: &ClusterConn) -> Result<Monitoring, String> {
    profile::load(pool, &conn.cluster, None)
        .await?
        .profile
        .monitoring
        .ok_or_else(|| "The profile has no `monitoring` section".to_string())
}

fn labels(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| (key.clone(), value.as_str().unwrap_or_default().to_string()))
        .collect()
}

pub fn parse_range(answer: &Value) -> Result<Vec<Series>, String> {
    if answer["status"] != "success" {
        return Err(answer["error"].as_str().unwrap_or("Prometheus refused the query").to_string());
    }
    Ok(answer["data"]["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|series| Series {
            labels: labels(&series["metric"]),
            points: series["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|point| {
                    let value: f64 = point[1].as_str()?.parse().ok()?;
                    // NaN (0/0 in a ratio) cannot be drawn and is not valid JSON either.
                    value.is_finite().then_some((point[0].as_f64()?, value))
                })
                .collect(),
        })
        .collect())
}

pub fn parse_alerts(answer: &Value) -> Vec<Alert> {
    let mut alerts: Vec<Alert> = answer
        .as_array()
        .into_iter()
        .flatten()
        .map(|alert| {
            let labels = labels(&alert["labels"]);
            Alert {
                fingerprint: alert["fingerprint"].as_str().unwrap_or_default().to_string(),
                name: labels.get("alertname").cloned().unwrap_or_default(),
                severity: labels.get("severity").cloned().unwrap_or_else(|| "none".to_string()),
                state: alert["status"]["state"].as_str().unwrap_or("active").to_string(),
                summary: alert["annotations"]["summary"].as_str().unwrap_or_default().to_string(),
                description: alert["annotations"]["description"].as_str().unwrap_or_default().to_string(),
                starts_at: alert["startsAt"].as_str().unwrap_or_default().to_string(),
                labels,
            }
        })
        .collect();
    alerts.sort_by(|a, b| b.starts_at.cmp(&a.starts_at));
    alerts
}

pub fn parse_issues(answer: &Value) -> Vec<ErrorIssue> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .map(|issue| ErrorIssue {
            id: issue["id"].as_str().map(str::to_string).unwrap_or_else(|| issue["id"].to_string()),
            title: issue["title"].as_str().unwrap_or_default().to_string(),
            culprit: issue["culprit"].as_str().unwrap_or_default().to_string(),
            level: issue["level"].as_str().unwrap_or("error").to_string(),
            // Sentry sends the count as a string, GlitchTip as a number.
            count: issue["count"]
                .as_u64()
                .or_else(|| issue["count"].as_str().and_then(|c| c.parse().ok()))
                .unwrap_or(0),
            first_seen: issue["firstSeen"].as_str().unwrap_or_default().to_string(),
            last_seen: issue["lastSeen"].as_str().unwrap_or_default().to_string(),
            project: issue["project"]["slug"].as_str().unwrap_or_default().to_string(),
        })
        .collect()
}

/// A range query: `minutes` back from now, with a step that gives about 240 points.
#[tauri::command]
pub async fn prometheus_range(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    query: String,
    minutes: i64,
) -> CmdResult<Vec<Series>> {
    let conn: Arc<ClusterConn> = clusters.get(pool.inner(), &cluster_id).await?;
    let target = monitoring(pool.inner(), &conn)
        .await?
        .prometheus
        .ok_or("The profile names no Prometheus")?;
    let minutes = minutes.clamp(5, 60 * 24 * 14);
    let end = Utc::now();
    let start = end - Duration::minutes(minutes);
    let step = (minutes * 60 / 240).max(15);
    let path = format!(
        "/api/v1/query_range?query={}&start={}&end={}&step={step}",
        encode(&query),
        start.timestamp(),
        end.timestamp()
    );
    let answer: Value = http::json(&conn.client, &target, "GET", &path, &[], None).await?;
    parse_range(&answer)
}

#[tauri::command]
pub async fn list_alerts(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
) -> CmdResult<Vec<Alert>> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let target = monitoring(pool.inner(), &conn)
        .await?
        .alertmanager
        .ok_or("The profile names no Alertmanager")?;
    let answer: Value = http::json(&conn.client, &target, "GET", "/api/v2/alerts", &[], None).await?;
    Ok(parse_alerts(&answer))
}

/// The alerts that fire now and are not silenced. `None` = no Alertmanager to ask.
pub async fn firing(pool: &DbPool, conn: &ClusterConn) -> Result<Option<Vec<Alert>>, String> {
    if conn.cluster.repo_path.is_none() {
        return Ok(None);
    }
    let Some(target) = alertmanager(pool, conn).await? else {
        return Ok(None);
    };
    let answer: Value = http::json(&conn.client, &target, "GET", "/api/v2/alerts", &[], None).await?;
    Ok(Some(parse_alerts(&answer).into_iter().filter(|a| a.state == "active").collect()))
}

/// Where the stack's Alertmanager is. Kept for a while: this is asked every minute, and reading
/// the profile can take an SSH connection.
async fn alertmanager(pool: &DbPool, conn: &ClusterConn) -> Result<Option<ServiceRef>, String> {
    type Known = HashMap<String, (Instant, Option<ServiceRef>)>;
    static KNOWN: OnceLock<tokio::sync::Mutex<Known>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    if let Some((at, target)) = known.lock().await.get(&conn.cluster.id) {
        if at.elapsed() < std::time::Duration::from_secs(600) {
            return Ok(target.clone());
        }
    }
    let target = profile::load(pool, &conn.cluster, None)
        .await?
        .profile
        .monitoring
        .and_then(|m| m.alertmanager);
    known.lock().await.insert(conn.cluster.id.clone(), (Instant::now(), target.clone()));
    Ok(target)
}

pub async fn post_silence(
    client: &kube::Client,
    target: &ServiceRef,
    labels: &BTreeMap<String, String>,
    minutes: i64,
    comment: &str,
) -> Result<String, String> {
    if labels.is_empty() {
        return Err("A silence needs at least one label to match".to_string());
    }
    let now = Utc::now();
    let body = json!({
        "matchers": labels.iter().map(|(name, value)| json!({
            "name": name, "value": value, "isRegex": false, "isEqual": true,
        })).collect::<Vec<_>>(),
        "startsAt": now.to_rfc3339(),
        "endsAt": (now + Duration::minutes(minutes.clamp(5, 60 * 24 * 7))).to_rfc3339(),
        "createdBy": "infra-panel",
        "comment": if comment.trim().is_empty() { "Silenced from the panel" } else { comment.trim() },
    });
    http::json::<Value>(client, target, "POST", "/api/v2/silences", &[], Some(&body))
        .await
        .map(|answer| answer["silenceID"].as_str().unwrap_or_default().to_string())
}

/// Silences one alert (matched on all its labels) for a while.
#[tauri::command]
pub async fn silence_alert(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    labels: BTreeMap<String, String>,
    minutes: i64,
    comment: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let target = monitoring(pool.inner(), &conn)
        .await?
        .alertmanager
        .ok_or("The profile names no Alertmanager")?;
    let result = post_silence(&conn.client, &target, &labels, minutes, &comment).await;
    audit::record(
        pool.inner(),
        "cluster",
        &cluster_id,
        "silence-alert",
        labels.get("alertname").map(String::as_str).unwrap_or("alert"),
        Some(format!("minutes={minutes}")),
        &result,
    )
    .await;
    result
}

#[tauri::command]
pub async fn set_errors_token(cluster_id: String, token: String) -> CmdResult<()> {
    if token.trim().is_empty() {
        return secrets::delete(&errors_account(&cluster_id));
    }
    secrets::set(&errors_account(&cluster_id), token.trim().as_bytes())
}

#[tauri::command]
pub async fn has_errors_token(cluster_id: String) -> CmdResult<bool> {
    Ok(matches!(secrets::get(&errors_account(&cluster_id)), Ok(Some(_))))
}

#[tauri::command]
pub async fn list_errors(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    cluster_id: String,
    cursor: Option<String>,
    search: Option<String>,
) -> CmdResult<ErrorPage> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let tracker = monitoring(pool.inner(), &conn)
        .await?
        .errors
        .ok_or("The profile names no error tracker")?;
    let token = secrets::get_string(&errors_account(&cluster_id))?
        .ok_or("No API token saved for the error tracker")?;
    let mut path = format!(
        "/api/0/organizations/{}/issues/?query={}&limit={ERRORS_PER_PAGE}",
        encode(&tracker.organization),
        encode(&issue_query(&search.unwrap_or_default()))
    );
    if let Some(cursor) = cursor {
        path.push_str(&format!("&cursor={}", encode(&cursor)));
    }
    let response = http::request(
        &conn.client,
        &tracker.service,
        "GET",
        &path,
        &[("Authorization", format!("Bearer {token}"))],
        None,
    )
    .await?;
    if !(200..300).contains(&response.status) {
        let text = String::from_utf8_lossy(&response.body);
        return Err(format!(
            "{} answered {}: {}",
            tracker.service,
            response.status,
            text.chars().take(300).collect::<String>()
        ));
    }
    let answer: Value = serde_json::from_slice(&response.body)
        .map_err(|e| format!("{}: unexpected answer: {e}", tracker.service))?;
    let link = response.link.unwrap_or_default();
    Ok(ErrorPage {
        issues: parse_issues(&answer),
        next: link_cursor(&link, "next"),
        previous: link_cursor(&link, "previous"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_range_answer_and_drops_what_cannot_be_drawn() {
        let answer = json!({
            "status": "success",
            "data": { "resultType": "matrix", "result": [
                { "metric": { "pod": "ordering-1" }, "values": [[1766400000, "1.5"], [1766400015, "NaN"], [1766400030, "2"]] }
            ]}
        });
        let series = parse_range(&answer).unwrap();
        assert_eq!(series[0].labels["pod"], "ordering-1");
        assert_eq!(series[0].points, vec![(1766400000.0, 1.5), (1766400030.0, 2.0)]);
        assert_eq!(
            parse_range(&json!({ "status": "error", "error": "parse error" })).unwrap_err(),
            "parse error"
        );
    }

    #[test]
    fn reads_alerts_newest_first() {
        let alerts = parse_alerts(&json!([
            { "fingerprint": "a", "labels": { "alertname": "PodDown", "severity": "critical" },
              "annotations": { "summary": "ordering is down" }, "status": { "state": "active" }, "startsAt": "2026-12-22T10:00:00Z" },
            { "fingerprint": "b", "labels": { "alertname": "DiskFull" },
              "annotations": {}, "status": { "state": "suppressed" }, "startsAt": "2026-12-22T11:00:00Z" }
        ]));
        assert_eq!(alerts[0].name, "DiskFull");
        assert_eq!((alerts[0].severity.as_str(), alerts[0].state.as_str()), ("none", "suppressed"));
        assert_eq!(alerts[1].summary, "ordering is down");
    }

    #[test]
    fn reads_the_neighbour_pages_from_the_link_header() {
        let link = r#"<http://x/api/0/issues/?cursor=p1>; rel="previous"; results="false"; cursor="p1", <http://x/api/0/issues/?cursor=n1>; rel="next"; results="true"; cursor="n1""#;
        assert_eq!(link_cursor(link, "next"), Some("n1".to_string()));
        // A page the tracker names but says is empty is no page.
        assert_eq!(link_cursor(link, "previous"), None);
        assert_eq!(link_cursor("", "next"), None);
    }

    #[test]
    fn typed_text_becomes_a_match_anywhere_in_the_title() {
        assert_eq!(issue_query("  "), "is:unresolved");
        assert_eq!(issue_query("stoc"), "is:unresolved stoc*");
        assert_eq!(issue_query(" job_failed:  \"stock\" "), "is:unresolved job_failed stock*");
    }

    #[test]
    fn reads_issues_from_sentry_and_glitchtip() {
        let issues = parse_issues(&json!([
            { "id": "12", "title": "TypeError", "culprit": "orders.ts", "level": "error", "count": "40",
              "firstSeen": "a", "lastSeen": "b", "project": { "slug": "ordering" } },
            { "id": 13, "title": "Timeout", "count": 3 }
        ]));
        assert_eq!((issues[0].id.as_str(), issues[0].count, issues[0].project.as_str()), ("12", 40, "ordering"));
        assert_eq!((issues[1].id.as_str(), issues[1].count, issues[1].level.as_str()), ("13", 3, "error"));
    }
}
