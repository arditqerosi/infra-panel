//! Removes the copies whose time is over, while the app is open.

use super::copies::{self, Preview};
use super::setup::middlewares;
use super::{remove, GRANT, PREVIEW};
use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::repository;
use crate::cluster::service::{ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::k8s::rights::{within, ANSWER_WITHIN};
use crate::notify;
use chrono::{DateTime, Utc};
use kube::api::ListParams;
use kube::client::Body;
use kube::Client;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;

const EVERY: Duration = Duration::from_secs(10 * 60);
const LOOK_WITHIN: Duration = Duration::from_secs(120);

/// The time of the cluster: a computer with a wrong clock must not remove copies too early.
pub async fn time(client: &Client) -> Result<DateTime<Utc>, String> {
    let request = http::Request::get("/version").body(Body::empty()).map_err(|e| e.to_string())?;
    let answer = tokio::time::timeout(ANSWER_WITHIN, client.send(request)).await.map_err(|_| "The cluster does not answer")?.map_err(|e| e.to_string())?;
    let date = answer.headers().get("date").and_then(|d| d.to_str().ok()).ok_or("The cluster does not say what time it is")?;
    DateTime::parse_from_rfc2822(date).map(|d| d.with_timezone(&Utc)).map_err(|e| e.to_string())
}

/// Passwords of copies that somebody deleted with another tool. The rules are read first: a copy
/// that is being made has its namespace before its rule.
async fn sweep(client: &Client) -> Result<(), String> {
    let rules = within("list passwords of copies", GRANT, middlewares(client).list(&ListParams::default().labels(&format!("{PREVIEW}=true")))).await?;
    if rules.items.is_empty() {
        return Ok(());
    }
    let there = copies::namespaces(client).await?;
    for name in rules.items.into_iter().filter_map(|rule| rule.metadata.name).filter(|name| !there.contains(name)) {
        remove::remove_password(client, &name).await?;
    }
    Ok(())
}

pub type Removed = Vec<(Preview, Result<(), String>)>;

/// Starts the removal of every copy of this row that ended. What was done is in `done` also when it
/// is stopped halfway.
pub async fn remove_ended(conn: &ClusterConn, now: DateTime<Utc>, done: &mut Removed) -> Result<(), String> {
    for copy in copies::all(&conn.client).await? {
        if copy.state == "removing" || !copies::belongs(&conn.cluster, &copy) || copies::ended(&copy, now) != Some(true) {
            continue;
        }
        let result = async {
            // Read again: somebody could have kept it longer a moment ago.
            let (namespace, fresh, _) = copies::find(&conn.client, &conn.cluster, &copy.namespace).await?;
            if copies::ended(&fresh, now) != Some(true) {
                return Ok(false);
            }
            remove::start(&conn.client, &conn.cluster, &copy.namespace, namespace.metadata.uid.as_deref().unwrap_or_default()).await.map(|_| true)
        }
        .await;
        if result != Ok(false) {
            done.push((copy, result.map(|_| ())));
        }
    }
    Ok(())
}

/// The open connection of the cluster, or those of its projects when only they are open.
async fn open(clusters: &SharedClusterManager, cluster: &Cluster, rows: &[Cluster]) -> Vec<Arc<ClusterConn>> {
    if let Some(conn) = clusters.connected(&cluster.id).await {
        return vec![conn];
    }
    let mut found = Vec::new();
    for project in rows.iter().filter(|c| c.part_of.as_ref() == Some(&cluster.id) && !c.read_only) {
        found.extend(clusters.connected(&project.id).await);
    }
    found
}

pub async fn watch(app: AppHandle, pool: DbPool, clusters: SharedClusterManager) {
    // Told once for each copy, not every ten minutes.
    let mut told: Vec<String> = Vec::new();
    loop {
        tokio::time::sleep(EVERY).await;
        let rows = repository::list(&pool).await.unwrap_or_default();
        let mut conns = Vec::new();
        for cluster in rows.iter().filter(|c| c.part_of.is_none() && !c.read_only) {
            // Only those that are open or watched anyway: nothing here should open a connection.
            conns.extend(open(&clusters, cluster, &rows).await);
        }
        for conn in conns {
            let cluster = &conn.cluster;
            let mut done = Removed::new();
            let _ = tokio::time::timeout(LOOK_WITHIN, async {
                remove_ended(&conn, time(&conn.client).await?, &mut done).await?;
                sweep(&conn.client).await
            })
            .await;
            for (copy, result) in done {
                audit::record(&pool, "cluster", &cluster.id, "remove preview", &copy.namespace, Some("its time was over".to_string()), &result).await;
                match &result {
                    Ok(()) => notify::send(&app, "Preview removed", &format!("{}: the time of {} was over", cluster.name, copy.name)),
                    Err(error) if !told.contains(&copy.namespace) => {
                        notify::send(&app, "Preview not removed", &format!("{}: {}: {error}", cluster.name, copy.name));
                        told.push(copy.namespace);
                    }
                    Err(_) => {}
                }
            }
        }
    }
}
