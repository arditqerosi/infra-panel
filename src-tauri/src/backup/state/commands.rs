//! What the screens call.

use super::automatic::{copy_from_any, copy_on, machine, made_here};
use super::copy::{folder_of, open, About, NAME, SERVICE};
use super::restore::{new_server, path_of, same_servers, On, Step};
use super::settings::{save, settings, state, Settings};
use crate::audit;
use crate::backup::commands::copies_folder;
use crate::backup::copies::{merge, Place};
use crate::backup::schedule::ScheduleState;
use crate::backup::service::{Backup, Busy, Reason};
use crate::cluster::service::SharedClusterManager;
use crate::cluster::setup::check::{check_addition, ChosenServer};
use crate::cluster::setup::commands::{changeable, new_node, nothing_in_the_way, Claim};
use crate::cluster::setup::config::k3s_config;
use crate::cluster::setup::network::Role;
use crate::cluster::setup::remote::Machine;
use crate::cluster::setup::repository::{self as setups, ClusterSetup, NodeState, SetupNode};
use crate::cluster::setup::token_account;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::watch::SharedWatchManager;
use crate::secrets;
use crate::server::model::Server;
use crate::server::security::Finding;
use crate::tunnel::is_reached;
use futures::future::join_all;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::path::Path;
use tauri::{AppHandle, State};

const NOT_MADE_HERE: &str = "This app did not create this cluster, so it cannot copy its state.";

#[derive(Debug, Serialize)]
pub struct StateCopies {
    /// False for a cluster that this app did not create: there is nothing else to show then.
    pub possible: bool,
    /// `on_server` = on this computer.
    pub copies: Vec<Backup>,
    pub copies_error: Option<String>,
    pub settings: Settings,
    pub state: Option<ScheduleState>,
}

async fn cluster(pool: &DbPool, cluster_id: &str) -> Result<ClusterSetup, String> {
    made_here(pool, cluster_id).await?.ok_or_else(|| NOT_MADE_HERE.to_string())
}

#[tauri::command]
pub async fn list_state_copies(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<StateCopies> {
    let (pool, root, folder) = (pool.inner(), copies_folder(&app), folder_of(&cluster_id));
    let settings = settings(pool, &cluster_id).await?;
    let second = async {
        match Place::of(pool, &root, settings.copy_to.as_deref()).await? {
            Some(place) => place.list(&folder).await,
            None => Ok(Vec::new()),
        }
    };
    let (second, copies_error) = second.await.map_or_else(|e| (Vec::new(), Some(e)), |copies| (copies, None));
    Ok(StateCopies {
        possible: made_here(pool, &cluster_id).await?.is_some(),
        copies: merge(Place::Local(root.clone()).list(&folder).await?, second),
        copies_error,
        state: state(pool, &cluster_id).await?,
        settings,
    })
}

#[tauri::command]
pub async fn set_state_settings(pool: State<'_, DbPool>, cluster_id: String, settings: Settings) -> CmdResult<()> {
    save(pool.inner(), &cluster_id, &settings).await
}

#[tauri::command]
pub async fn copy_state_now(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<()> {
    let (pool, root) = (pool.inner(), copies_folder(&app));
    let setup = cluster(pool, &cluster_id).await?;
    let _busy = Busy::start(&folder_of(&cluster_id))?;
    let result = async {
        copy_from_any(pool, &root, &setup, Reason::Manual).await?;
        copy_on(pool, &root, &cluster_id).await
    }
    .await;
    audit::record(pool, "cluster", &cluster_id, "copy-state", &setup.name, None, &result).await;
    result
}

#[tauri::command]
pub async fn delete_state_copy(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, file: String) -> CmdResult<()> {
    let (pool, root, folder) = (pool.inner(), copies_folder(&app), folder_of(&cluster_id));
    let _busy = Busy::start(&folder)?;
    let result = async {
        let second = Place::of(pool, &root, settings(pool, &cluster_id).await?.copy_to.as_deref()).await?;
        // The second place first: a copy that is left behind there would be the harder one to notice.
        for place in second.into_iter().chain([Place::Local(root.clone())]) {
            if place.list(&folder).await?.iter().any(|b| b.file == file) {
                place.delete(&folder, SERVICE, NAME, &file).await?;
            }
        }
        Ok(())
    }
    .await;
    audit::record(pool, "cluster", &cluster_id, "delete-state-copy", &file, None, &result).await;
    result
}

/// Opens a copy. One that is only left in the second place comes back to this computer first.
async fn copy(pool: &DbPool, root: &Path, cluster_id: &str, file: &str) -> Result<(About, Vec<u8>), String> {
    let folder = folder_of(cluster_id);
    if !Place::Local(root.to_path_buf()).list(&folder).await?.iter().any(|b| b.file == file) {
        if let Some(place) = Place::of(pool, root, settings(pool, cluster_id).await?.copy_to.as_deref()).await? {
            if let Some(there) = place.list(&folder).await?.iter().find(|b| b.file == file) {
                place.bring_here(root, &folder, there).await?;
            }
        }
    }
    open(root, cluster_id, file).await
}

struct Seen {
    machine: Machine,
    on: On,
    /// Why it does not answer.
    silent: Option<String>,
}

async fn look(pool: &DbPool, setup: &ClusterSetup, role: Role) -> Result<Vec<Seen>, String> {
    let seen = setup.nodes.iter().filter(|n| n.role == role).map(|node| async move {
        let machine = machine(pool, node).await?;
        let silent = is_reached(&machine.server).await.err();
        Ok(Seen { on: On { node: node.clone(), root: machine.server.username == "root" }, machine, silent })
    });
    join_all(seen).await.into_iter().collect()
}

#[derive(Debug, Serialize)]
pub struct RestorePlan {
    /// The first control server: the copy goes there.
    pub first: String,
    /// Control servers that do not answer. With one of them this way does not work.
    pub silent: Vec<String>,
    pub steps: Vec<Step>,
}

/// For a cluster whose control servers all still exist.
#[tauri::command]
pub async fn plan_state_restore(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, file: String) -> CmdResult<RestorePlan> {
    let setup = cluster(pool.inner(), &cluster_id).await?;
    plan(pool.inner(), &copies_folder(&app), &setup, &file).await
}

async fn plan(pool: &DbPool, root: &Path, setup: &ClusterSetup, file: &str) -> Result<RestorePlan, String> {
    let (about, _) = copy(pool, root, &setup.id, file).await?;
    let controls = look(pool, setup, Role::Control).await?;
    Ok(RestorePlan {
        first: controls.first().map(|c| c.on.node.name.clone()).unwrap_or_default(),
        silent: controls.iter().filter(|c| c.silent.is_some()).map(|c| c.on.node.name.clone()).collect(),
        steps: same_servers(&about, file, &controls.iter().map(|c| c.on.clone()).collect::<Vec<_>>(), &setup.nodes),
    })
}

/// Puts the opened copy on the first control server. Nothing is restored by that.
#[tauri::command]
pub async fn put_state_copy(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, file: String) -> CmdResult<()> {
    let pool = pool.inner();
    let setup = changeable(pool, &cluster_id).await?;
    let result = put(pool, &copies_folder(&app), &setup, &file).await;
    audit::record(pool, "cluster", &cluster_id, "put-state-copy", &setup.name, Some(file), &result).await;
    result
}

async fn put(pool: &DbPool, root: &Path, setup: &ClusterSetup, file: &str) -> Result<(), String> {
    let first = setup.nodes.iter().find(|n| n.role == Role::Control).ok_or(NOT_MADE_HERE)?;
    let (_, state) = copy(pool, root, &setup.id, file).await?;
    let machine = machine(pool, first).await?;
    is_reached(&machine.server).await.map_err(|why| format!("{}: {why}", first.name))?;
    machine.put_state(&path_of(file), &state).await
}

#[derive(Debug, Serialize)]
pub struct Prepared {
    /// What has to be solved first. Nothing was changed then.
    pub findings: Vec<Finding>,
    pub steps: Vec<Step>,
    /// Old control servers and workers that did not answer.
    pub silent: Vec<String>,
}

/// Gets another server ready to take the place of all control servers: k3s is installed there and
/// not started, and the workers that answer are told where it is. The person runs the rest.
#[tauri::command]
pub async fn prepare_state_server(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, file: String, server_id: String) -> CmdResult<Prepared> {
    let pool = pool.inner();
    let setup = changeable(pool, &cluster_id).await?;
    let result = prepare(pool, &copies_folder(&app), &setup, &file, &server_id).await;
    audit::record(pool, "cluster", &cluster_id, "prepare-state-server", &server_id, Some(file), &result).await;
    result
}

fn control_node(server: &Server, address: String) -> SetupNode {
    SetupNode {
        server_id: server.id.clone(),
        name: server.name.clone(),
        role: Role::Control,
        address,
        state: NodeState::Ready,
        detail: String::new(),
        started: true,
        was_ready: true,
        member: false,
    }
}

async fn prepare(pool: &DbPool, root: &Path, setup: &ClusterSetup, file: &str, server_id: &str) -> Result<Prepared, String> {
    let servers: Vec<String> = setup.nodes.iter().map(|n| n.server_id.clone()).chain([server_id.to_string()]).collect();
    nothing_in_the_way(pool, &servers).await?;
    let _claim = Claim::new(&setup.id, servers)?;
    let (about, state) = copy(pool, root, &setup.id, file).await?;
    let (controls, workers) = tokio::try_join!(look(pool, setup, Role::Control), look(pool, setup, Role::Worker))?;
    for control in controls.iter().filter(|c| c.silent.is_none()) {
        // Two servers that both think they are the cluster would drift apart.
        if control.machine.api_ready().await? {
            return Err(format!("{} still runs the cluster, so another server must not take its place. Restore on the servers it has.", control.on.node.name));
        }
    }
    let names = |all: &[Seen]| all.iter().filter(|s| s.silent.is_some()).map(|s| s.on.node.name.clone()).collect::<Vec<_>>();
    let silent: Vec<String> = names(&controls).into_iter().chain(names(&workers)).collect();
    let (answering, workers): (Vec<Seen>, Vec<Seen>) = (controls.into_iter().filter(|s| s.silent.is_none()).collect(), workers.into_iter().filter(|s| s.silent.is_none()).collect());

    let server = crate::server::service::find(pool, server_id).await?;
    let there = Machine::new(server.clone(), Role::Control, Ipv4Addr::LOCALHOST);
    // Prepared before, and the window was closed: its own k3s must not be in the way.
    is_reached(&server).await.map_err(|why| format!("{}: {why}", server.name))?;
    let before = there.replacement_for(&setup.id).await?;
    let again = before.is_some();
    let new = if let Some(address) = before {
        control_node(&server, address)
    } else {
        let rest = ClusterSetup { nodes: workers.iter().map(|w| w.on.node.clone()).collect(), ..setup.clone() };
        let checked = check_addition(pool, &rest, &[ChosenServer { server_id: server_id.to_string(), role: Role::Control }]).await?;
        if !checked.ready {
            let findings = checked.servers.into_iter().flat_map(|s| s.findings.into_iter().map(move |f| Finding { title: format!("{}: {}", s.name, f.title), ..f }));
            return Ok(Prepared { findings: findings.chain(checked.findings).collect(), steps: Vec::new(), silent });
        }
        new_node(checked.servers.into_iter().find(|s| s.server_id == server_id).ok_or("The server was not checked")?)?
    };
    let there = machine(pool, &new).await?;
    let addresses: Vec<Ipv4Addr> = workers.iter().map(|w| w.machine.address).chain([there.address]).collect();
    // The commands were run there already: only the last ones may be missing.
    if !(again && there.api_ready().await?) {
        there.note_as_replacement(&setup.id).await?;
        there.prepare(&setup.id, &k3s_config(Role::Control, there.address, &[there.address], setup.network, &about.token), &addresses).await?;
        there.put_state(&path_of(file), &state).await?;
    }
    let old: Vec<Ipv4Addr> = setup.nodes.iter().filter(|n| n.role == Role::Control).filter_map(|n| n.address.parse().ok()).collect();
    for worker in &workers {
        let told = async {
            worker.machine.let_through(&setup.id, &addresses).await?;
            for old in &old {
                worker.machine.follow(*old, there.address).await?;
            }
            Ok::<_, String>(())
        };
        told.await.map_err(|why| format!("{}: {why}", worker.on.node.name))?;
    }
    let on = |seen: &[Seen]| seen.iter().map(|s| s.on.clone()).collect::<Vec<_>>();
    let new = On { node: new, root: there.server.username == "root" };
    Ok(Prepared { findings: Vec::new(), steps: new_server(&about, file, &new, &on(&answering), &on(&workers)), silent })
}

/// The commands were run, and the cluster works on the new server: the app uses it from now on.
#[tauri::command]
pub async fn use_state_server(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, watches: State<'_, SharedWatchManager>, cluster_id: String, file: String, server_id: String) -> CmdResult<()> {
    let pool = pool.inner();
    let setup = changeable(pool, &cluster_id).await?;
    let result = use_it(pool, &copies_folder(&app), &setup, &file, &server_id).await;
    audit::record(pool, "cluster", &cluster_id, "use-state-server", &server_id, None, &result).await;
    result?;
    crate::cluster::access::connect_again(pool, &clusters, &watches, &cluster_id).await;
    Ok(())
}

async fn use_it(pool: &DbPool, root: &Path, setup: &ClusterSetup, file: &str, server_id: &str) -> Result<(), String> {
    let server = crate::server::service::find(pool, server_id).await?;
    // Its address is noted there: the one that the other servers know.
    let machine = Machine::new(server.clone(), Role::Control, Ipv4Addr::LOCALHOST);
    let address = machine.replacement_for(&setup.id).await?.ok_or_else(|| format!("{} was not prepared for this cluster.", server.name))?;
    if !machine.api_ready().await? {
        return Err(format!("Kubernetes does not answer on {} yet. Run the commands first.", server.name));
    }
    if !machine.nodes().await?.iter().any(|n| n.ready && n.address == address) {
        return Err(format!("{} is not ready yet. Try again in a minute.", server.name));
    }
    let (about, _) = copy(pool, root, &setup.id, file).await?;
    if secrets::get_string(&token_account(&setup.id))?.as_ref() != Some(&about.token) {
        secrets::set(&token_account(&setup.id), about.token.as_bytes())?;
    }
    setups::replace_controls(pool, &setup.id, &control_node(&server, address)).await
}

#[cfg(test)]
#[path = "../../../tests/feature/backup/state.rs"]
mod live_tests;
