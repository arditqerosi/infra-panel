//! Backups that nobody starts by hand: on a schedule, and before a deploy.

use super::settings::{settings, state, Settings};
use super::transfer::dump_all;
use crate::backup::commands::copies_folder;
use crate::backup::copies::Place;
use crate::backup::schedule;
use crate::backup::service::{Busy, Reason};
use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::service::{connect_once, ClusterConn};
use crate::db::DbPool;
use crate::error::map_err;
use crate::notify;
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;
use std::path::Path;
use tauri::AppHandle;

/// Brings the second place up to date, when there is one.
pub(super) async fn copy(pool: &DbPool, root: &Path, cluster_id: &str) -> Result<(), String> {
    let copied = async {
        match Place::of(pool, root, settings(pool, cluster_id).await?.copy_to.as_deref()).await? {
            Some(place) => place.sync_from_here(root, cluster_id).await,
            None => Ok(()),
        }
    };
    copied.await.map_err(|e| format!("The backup is on this computer, but it was not copied. {e}"))
}

/// Before a deploy: one line for each database.
pub async fn before_deploy(conn: &ClusterConn, root: &Path) -> Result<Vec<String>, String> {
    let _busy = Busy::start(&conn.cluster.id)?;
    let look = dump_all(&conn.client, root, &conn.cluster, Reason::BeforeDeploy, |_| true).await?;
    if look.targets.is_empty() && look.not_covered.is_empty() {
        return Ok(vec!["No running database found: nothing was backed up.".to_string()]);
    }
    let done = look.targets.iter().map(|t| format!("Backed up {} ({}).", t.database.name, t.database.service));
    Ok(done.chain(look.not_covered.iter().map(|what| format!("Not backed up. {what}"))).collect())
}

/// The time of the newest backup of each workload, and what is set for them.
pub async fn newest_backups(pool: &DbPool, root: &Path, cluster_id: &str) -> Result<(BTreeMap<String, DateTime<Utc>>, Settings), String> {
    let mut newest: BTreeMap<String, DateTime<Utc>> = BTreeMap::new();
    for backup in Place::Local(root.to_path_buf()).list(cluster_id).await? {
        let Ok(at) = DateTime::parse_from_rfc3339(&backup.at) else { continue };
        let known = newest.entry(backup.service).or_insert(at.to_utc());
        *known = (*known).max(at.to_utc());
    }
    Ok((newest, settings(pool, cluster_id).await?))
}

async fn run_if_due(app: &AppHandle, pool: &DbPool, cluster: Cluster) -> Result<(), String> {
    let settings = settings(pool, &cluster.id).await?;
    let (Some(every), Some(state)) = (settings.schedule.as_deref(), state(pool, &cluster.id).await?) else { return Ok(()) };
    let Some(slot) = schedule::due(&state, every, settings.hour) else { return Ok(()) };
    let Ok(_busy) = Busy::start(&cluster.id) else { return Ok(()) };

    let (id, name, root) = (cluster.id.clone(), cluster.name.clone(), copies_folder(app));
    let tried_at = chrono::Utc::now();
    let result = async {
        let conn = connect_once(pool, cluster).await?;
        let made = Place::Local(root.clone()).list(&id).await?;
        // One that has its backup from an earlier try does not get another.
        let look = dump_all(&conn.client, &root, &conn.cluster, Reason::Schedule, |d| !schedule::is_made(&made, d, slot)).await?;
        if look.targets.is_empty() {
            return Err("No database that can be backed up is running in this cluster".to_string());
        }
        copy(pool, &root, &id).await
    }
    .await;
    audit::record(pool, "cluster", &id, "scheduled-backup", &name, None, &result).await;
    sqlx::query("UPDATE cluster_backups SET tried_at = ?1, error = ?2, done_at = CASE WHEN ?2 IS NULL THEN ?1 ELSE done_at END WHERE cluster_id = ?3")
        .bind(tried_at.to_rfc3339())
        .bind(result.as_ref().err())
        .bind(&id)
        .execute(pool)
        .await
        .map_err(map_err)?;
    if let (Err(e), true) = (&result, schedule::is_first_try(&state, slot)) {
        notify::send(app, &format!("{name}: scheduled backup failed"), e);
    }
    Ok(())
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    loop {
        tokio::time::sleep(schedule::EVERY).await;
        let clusters = sqlx::query_as::<_, Cluster>("SELECT * FROM clusters WHERE id IN (SELECT cluster_id FROM cluster_backups WHERE schedule IS NOT NULL)")
            .fetch_all(&pool)
            .await
            .unwrap_or_default();
        for cluster in clusters {
            let name = cluster.name.clone();
            if let Err(e) = run_if_due(&app, &pool, cluster).await {
                eprintln!("Scheduled backup of {name}: {e}");
            }
        }
    }
}
