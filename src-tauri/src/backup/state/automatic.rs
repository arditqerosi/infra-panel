//! Copies that nobody starts by hand.

use super::copy::{folder_of, make, NAME, SERVICE};
use super::settings::{settings, start, state};
use crate::audit;
use crate::backup::commands::copies_folder;
use crate::backup::copies::Place;
use crate::backup::schedule;
use crate::backup::service::{Busy, Database, Kind, Reason};
use crate::cluster::setup::network::Role;
use crate::cluster::setup::remote::Machine;
use crate::cluster::setup::repository::{self as setups, ClusterSetup, Status};
use crate::db::DbPool;
use crate::error::map_err;
use crate::notify;
use crate::server::service as servers;
use crate::tunnel::is_reached;
use std::path::Path;
use tauri::AppHandle;

/// The finished cluster, when the app made it.
pub(super) async fn made_here(pool: &DbPool, cluster_id: &str) -> Result<Option<ClusterSetup>, String> {
    Ok(setups::find(pool, cluster_id).await?.filter(|setup| setup.status == Status::Done && setup.adds_to.is_none()))
}

pub(super) async fn machine(pool: &DbPool, node: &setups::SetupNode) -> Result<Machine, String> {
    let address = node.address.parse().map_err(|_| format!("{} has no usable address", node.name))?;
    Ok(Machine::new(servers::find(pool, &node.server_id).await?, node.role, address))
}

/// From the first control server that answers and runs the cluster.
pub(super) async fn copy_from_any(pool: &DbPool, root: &Path, setup: &ClusterSetup, reason: Reason) -> Result<(), String> {
    let mut missing = Vec::new();
    for node in setup.nodes.iter().filter(|n| n.role == Role::Control) {
        let made = async {
            let machine = machine(pool, node).await?;
            is_reached(&machine.server).await?;
            make(root, &setup.id, &setup.name, &machine, reason).await
        };
        match made.await {
            Ok(()) => return Ok(()),
            Err(why) => missing.push(format!("{}: {why}", node.name)),
        }
    }
    Err(missing.join("\n"))
}

/// Brings the second place up to date, when there is one.
pub(super) async fn copy_on(pool: &DbPool, root: &Path, cluster_id: &str) -> Result<(), String> {
    let copied = async {
        match Place::of(pool, root, settings(pool, cluster_id).await?.copy_to.as_deref()).await? {
            Some(place) => place.sync_from_here(root, &folder_of(cluster_id)).await,
            None => Ok(()),
        }
    };
    copied.await.map_err(|e| format!("The copy is on this computer, but not in the second place. {e}"))
}

async fn run_if_due(app: &AppHandle, pool: &DbPool, setup: &ClusterSetup) -> Result<(), String> {
    let Some(state) = state(pool, &setup.id).await? else { return start(pool, &setup.id).await };
    let settings = settings(pool, &setup.id).await?;
    let Some(slot) = settings.schedule.as_deref().and_then(|every| schedule::due(&state, every, settings.hour)) else { return Ok(()) };
    let folder = folder_of(&setup.id);
    let Ok(_busy) = Busy::start(&folder) else { return Ok(()) };

    let root = copies_folder(app);
    let tried_at = chrono::Utc::now();
    let result = async {
        // One that only did not get to the second place is not made again.
        let it = Database { service: SERVICE.to_string(), name: NAME.to_string(), kind: Kind::Sqlite, container: String::new() };
        if !schedule::is_made(&Place::Local(root.clone()).list(&folder).await?, &it, slot) {
            copy_from_any(pool, &root, setup, Reason::Schedule).await?;
        }
        copy_on(pool, &root, &setup.id).await
    }
    .await;
    audit::record(pool, "cluster", &setup.id, "scheduled-state-copy", &setup.name, None, &result).await;
    sqlx::query("UPDATE cluster_states SET tried_at = ?1, error = ?2, done_at = CASE WHEN ?2 IS NULL THEN ?1 ELSE done_at END WHERE cluster_id = ?3")
        .bind(tried_at.to_rfc3339())
        .bind(result.as_ref().err())
        .bind(&setup.id)
        .execute(pool)
        .await
        .map_err(map_err)?;
    if let (Err(e), true) = (&result, schedule::is_first_try(&state, slot)) {
        notify::send(app, &format!("{}: the state of the cluster was not copied", setup.name), e);
    }
    Ok(())
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    loop {
        tokio::time::sleep(schedule::EVERY).await;
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM clusters").fetch_all(&pool).await.unwrap_or_default();
        for id in ids {
            let result = async {
                match made_here(&pool, &id).await? {
                    Some(setup) => run_if_due(&app, &pool, &setup).await,
                    None => Ok(()),
                }
            };
            if let Err(e) = result.await {
                eprintln!("Copy of the state of cluster {id}: {e}");
            }
        }
    }
}
