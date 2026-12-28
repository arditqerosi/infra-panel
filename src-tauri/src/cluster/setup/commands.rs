use crate::audit;
use crate::cluster::access;
use crate::cluster::setup::check::{self, CheckedServer, ChosenServer, ClusterCheck};
use crate::cluster::setup::config::{firewall_table, k3s_config, HIDDEN_TOKEN, K3S_VERSION};
use crate::cluster::setup::install::Installation;
use crate::cluster::setup::network::{Kind, Role};
use crate::cluster::setup::repository::{self, ClusterSetup, NodeState, SetupNode, Status};
use crate::cluster::service::{ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::nodes::{DrainPlan, NodeState as ClusterNode};
use crate::k8s::volumes::LocalVolume;
use crate::notify;
use crate::secrets;
use crate::server::security::Finding;
use crate::server::{service, upkeep};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, State};

/// The key with which a server joins the cluster.
pub fn token_account(cluster_id: &str) -> String {
    format!("cluster:{cluster_id}:join-token")
}

struct Busy {
    servers: Vec<String>,
    stop: Arc<AtomicBool>,
}

/// What this app is creating or taking back now, by the id of the cluster.
fn busy() -> &'static Mutex<HashMap<String, Busy>> {
    static BUSY: OnceLock<Mutex<HashMap<String, Busy>>> = OnceLock::new();
    BUSY.get_or_init(Default::default)
}

pub fn is_busy(server_id: &str) -> bool {
    busy().lock().is_ok_and(|all| all.values().any(|b| b.servers.iter().any(|s| s == server_id)))
}

/// Holds the servers of a cluster until it is dropped.
pub(crate) struct Claim {
    id: String,
    stop: Arc<AtomicBool>,
}

impl Claim {
    pub(crate) fn new(id: &str, servers: Vec<String>) -> Result<Self, String> {
        let mut all = busy().lock().map_err(|e| e.to_string())?;
        if all.contains_key(id) || all.values().any(|b| b.servers.iter().any(|s| servers.contains(s))) {
            return Err("A cluster is already being created on one of these servers".to_string());
        }
        let stop = Arc::new(AtomicBool::new(false));
        all.insert(id.to_string(), Busy { servers, stop: stop.clone() });
        Ok(Self { id: id.to_string(), stop })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut all) = busy().lock() {
            all.remove(&self.id);
        }
    }
}

/// Two random UUIDs: 244 random bits, from the random source of the system.
fn new_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

#[derive(Debug, Deserialize)]
pub struct PlannedServer {
    pub name: String,
    pub role: Role,
    pub address: Ipv4Addr,
}

#[derive(Debug, Serialize)]
pub struct ServerFile {
    pub server: String,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct ClusterPreview {
    pub version: &'static str,
    pub configs: Vec<ServerFile>,
    pub firewall: String,
}

/// What will be written on the servers, without the token.
#[tauri::command]
pub async fn preview_cluster(servers: Vec<PlannedServer>, network: Option<Kind>) -> CmdResult<ClusterPreview> {
    let controls: Vec<Ipv4Addr> = servers.iter().filter(|s| s.role == Role::Control).map(|s| s.address).collect();
    let all: Vec<Ipv4Addr> = servers.iter().map(|s| s.address).collect();
    let network = network.unwrap_or(Kind::Private);
    let configs = servers
        .iter()
        .map(|s| ServerFile {
            server: s.name.clone(),
            text: format!("{}flannel-iface: <the network card with {}>\n", k3s_config(s.role, s.address, &controls, network, HIDDEN_TOKEN), s.address),
        })
        .collect();
    Ok(ClusterPreview { version: K3S_VERSION, configs, firewall: firewall_table(&all) })
}

#[derive(Debug, Deserialize)]
pub struct NewCluster {
    pub name: String,
    pub environment: String,
    /// Control servers first.
    pub chosen: Vec<ChosenServer>,
    /// The name again, as the person typed it.
    pub typed: String,
}

/// What the app does on these servers that must not be cut off.
pub(crate) async fn nothing_in_the_way(pool: &DbPool, servers: &[String]) -> Result<(), String> {
    for id in servers {
        let why = match upkeep::doing(id) {
            Some(what) => Some(format!("{what}.")),
            None => upkeep::in_the_way(pool, id).await?,
        };
        if let Some(why) = why {
            return Err(format!("{}: {why}", service::find(pool, id).await?.name));
        }
    }
    Ok(())
}

pub(crate) fn new_node(server: CheckedServer) -> Result<SetupNode, String> {
    Ok(SetupNode {
        address: server.address.ok_or_else(|| format!("{} has no usable address", server.name))?,
        server_id: server.server_id,
        name: server.name,
        role: server.role,
        state: NodeState::Waiting,
        detail: String::new(),
        started: false,
        was_ready: false,
        member: false,
    })
}

/// Starts to create it, and returns its id. The servers are checked once more: what the screen
/// showed can be old.
#[tauri::command]
pub async fn create_cluster(app: AppHandle, pool: State<'_, DbPool>, data: NewCluster) -> CmdResult<String> {
    let pool = pool.inner();
    let name = data.name.trim().to_string();
    if name.is_empty() || data.typed.trim() != name {
        return Err("Type the name of the cluster to confirm".to_string());
    }
    if !["production", "staging", "local"].contains(&data.environment.as_str()) {
        return Err("Unknown environment".to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let servers: Vec<String> = data.chosen.iter().map(|c| c.server_id.clone()).collect();
    nothing_in_the_way(pool, &servers).await?;
    let claim = Claim::new(&id, servers)?;
    let checked = check::check_chosen(pool, &data.chosen).await?;
    if !checked.ready {
        return Err("A server changed since the check, and cannot be used now. Go back and check again.".to_string());
    }
    let mut nodes = checked.servers.into_iter().map(new_node).collect::<Result<Vec<_>, _>>()?;
    nodes.sort_by_key(|node| node.role == Role::Worker);
    let setup = ClusterSetup {
        id: id.clone(),
        name,
        environment: data.environment,
        network: checked.network.unwrap_or(Kind::Private),
        status: Status::Running,
        message: None,
        doing: String::new(),
        log: String::new(),
        created_at: chrono::Utc::now().to_rfc3339(),
        adds_to: None,
        leaving: false,
        lost_claims: String::new(),
        gone: false,
        nodes,
    };
    // Without a place for the token, the cluster could never grow or be restored from here.
    let token = new_token();
    secrets::set(&token_account(&id), token.as_bytes())?;
    if let Err(e) = repository::save(pool, &setup).await {
        let _ = secrets::delete(&token_account(&id));
        return Err(e);
    }
    work(app, pool.clone(), setup, claim, false);
    Ok(id)
}

/// The finished cluster, when the app made it and nothing else changes its servers now.
pub(crate) async fn changeable(pool: &DbPool, id: &str) -> Result<ClusterSetup, String> {
    crate::cluster::service::ensure_writable(&crate::cluster::repository::find(pool, id).await?)?;
    let setup = repository::find(pool, id).await?.filter(|setup| setup.status == Status::Done);
    let setup = setup.ok_or("This app did not create this cluster, so it cannot add or remove its servers.")?;
    if repository::change_of(pool, id).await?.is_some() {
        return Err("The servers of this cluster are being changed already. Finish that first.".to_string());
    }
    Ok(setup)
}

/// A change of the servers of a finished cluster, with a record of its own.
fn change_record(cluster: ClusterSetup, nodes: Vec<SetupNode>, leaving: bool) -> ClusterSetup {
    ClusterSetup {
        id: uuid::Uuid::new_v4().to_string(),
        adds_to: Some(cluster.id),
        leaving,
        lost_claims: String::new(),
        gone: false,
        status: Status::Running,
        message: None,
        doing: String::new(),
        log: String::new(),
        created_at: chrono::Utc::now().to_rfc3339(),
        nodes,
        name: cluster.name,
        environment: cluster.environment,
        network: cluster.network,
    }
}

async fn start_change(app: AppHandle, pool: &DbPool, setup: ClusterSetup) -> Result<String, String> {
    let servers: Vec<String> = setup.nodes.iter().map(|n| n.server_id.clone()).collect();
    nothing_in_the_way(pool, &servers).await?;
    let claim = Claim::new(&setup.id, servers)?;
    repository::save(pool, &setup).await?;
    let id = setup.id.clone();
    work(app, pool.clone(), setup, claim, false);
    Ok(id)
}

/// `chosen`: only the new servers. The answer lists those of the cluster too.
#[tauri::command]
pub async fn check_added_servers(pool: State<'_, DbPool>, cluster_id: String, chosen: Vec<ChosenServer>) -> CmdResult<ClusterCheck> {
    let cluster = changeable(pool.inner(), &cluster_id).await?;
    check::check_addition(pool.inner(), &cluster, &chosen).await
}

/// Returns the id of the change; it is followed like the making of a cluster.
#[tauri::command]
pub async fn add_cluster_servers(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, chosen: Vec<ChosenServer>) -> CmdResult<String> {
    let pool = pool.inner();
    let cluster = changeable(pool, &cluster_id).await?;
    let checked = check::check_addition(pool, &cluster, &chosen).await?;
    if !checked.ready {
        return Err("A server changed since the check, and cannot be used now. Check again.".to_string());
    }
    let mut nodes = cluster.nodes.clone();
    nodes.iter_mut().for_each(|node| node.member = true);
    for server in checked.servers.into_iter().filter(|s| chosen.iter().any(|c| c.server_id == s.server_id)) {
        nodes.push(new_node(server)?);
    }
    start_change(app, pool, change_record(cluster, nodes, false)).await
}

#[derive(Debug, Serialize)]
pub struct RemovalPlan {
    pub server: String,
    pub role: Role,
    /// Why it cannot leave.
    pub refused: Option<String>,
    pub warning: Option<String>,
    pub drain: DrainPlan,
    /// Volumes that are only on this server. They are deleted with it.
    pub volumes: Vec<LocalVolume>,
    /// Claims of databases that have complete copies on other servers. They get a new copy.
    pub copied: Vec<String>,
    pub next: Option<Next>,
}

/// The app and its deploys go through the server that leaves, so another one takes over.
#[derive(Debug, Serialize)]
pub struct Next {
    pub server: String,
    /// Whether deploys will work from there. Empty when this cluster has no repository.
    pub deploys: Vec<Finding>,
}

/// `ready`: how many of the control servers that stay answer now.
fn refusal(node: &SetupNode, staying: usize, ready: usize, other_nodes: usize) -> Option<String> {
    if node.role == Role::Control && staying == 0 {
        return Some(format!("{} is the only control server, so the cluster would end with it. Add two more control servers first.", node.name));
    }
    if node.role == Role::Control && ready <= staying / 2 {
        return Some(format!("Only {ready} of the other {staying} control servers answer. Without {} the cluster would lose its majority and stop.", node.name));
    }
    (other_nodes == 0).then(|| "No other server takes apps, so everything here would stop.".to_string())
}

fn weaker(node: &SetupNode, staying: usize) -> Option<String> {
    if node.role == Role::Worker {
        return None;
    }
    match staying {
        1 => Some("One control server stays. When it dies, the cluster can no longer be managed.".to_string()),
        n if n > 0 && n % 2 == 0 => Some(format!("{n} control servers stay. That survives no more than {} would, so add a replacement soon.", n - 1)),
        _ => None,
    }
}

/// Which server of the cluster a node is. `None`: the app did not add it.
fn position(cluster: &ClusterSetup, nodes: &[ClusterNode], node: &str) -> Result<Option<usize>, String> {
    let address = nodes.iter().find(|n| n.name == node).map(|n| &n.address).ok_or("This node is no longer in the cluster")?;
    Ok(cluster.nodes.iter().position(|n| n.address == *address))
}

/// How many other control servers there are, and how many of them answer.
fn controls_without(cluster: &ClusterSetup, nodes: &[ClusterNode], i: usize) -> (usize, usize) {
    let staying = || cluster.nodes.iter().enumerate().filter(|(j, n)| *j != i && n.role == Role::Control);
    let answers = |s: &SetupNode| nodes.iter().any(|n| n.address == s.address && n.ready);
    (staying().count(), staying().filter(|(_, s)| answers(s)).count())
}

/// What it means to take a dead server out of its cluster.
#[derive(Debug, Serialize)]
pub struct GoneRemoval {
    pub role: Role,
    pub refused: Option<String>,
    pub warning: Option<String>,
}

pub(crate) async fn gone_removal(conn: &ClusterConn, cluster: &ClusterSetup, node: &str) -> Result<Option<(usize, GoneRemoval)>, String> {
    let nodes = crate::k8s::nodes::list(&conn.client).await?;
    let Some(i) = position(cluster, &nodes, node)? else { return Ok(None) };
    let leaving = &cluster.nodes[i];
    let (staying, ready) = controls_without(cluster, &nodes, i);
    let others = nodes.iter().filter(|n| n.name != node && n.ready).count();
    Ok(Some((i, GoneRemoval { role: leaving.role, refused: refusal(leaving, staying, ready, others), warning: weaker(leaving, staying) })))
}

/// The members in the order in which the work needs them, then the one that leaves.
fn without(cluster: ClusterSetup, i: usize) -> ClusterSetup {
    let mut nodes = cluster.nodes.clone();
    nodes.iter_mut().enumerate().for_each(|(j, node)| node.member = j != i);
    // The work is done from the first control server, so one that leaves cannot be it.
    let leaving = nodes.remove(i);
    nodes.push(leaving);
    nodes.sort_by_key(|node| node.role == Role::Worker);
    change_record(cluster, nodes, true)
}

pub(crate) async fn start_gone_removal(app: AppHandle, pool: &DbPool, conn: &ClusterConn, node: &str) -> Result<String, String> {
    let cluster = changeable(pool, &conn.cluster.id).await?;
    let (i, removal) = gone_removal(conn, &cluster, node).await?.ok_or("This node was not added by the app, so the app cannot remove it.")?;
    match removal.refused {
        Some(why) => Err(why),
        None => start_change(app, pool, ClusterSetup { gone: true, ..without(cluster, i) }).await,
    }
}

pub(super) async fn removal(conn: &ClusterConn, cluster: &ClusterSetup, node: &str) -> Result<(usize, RemovalPlan), String> {
    let nodes = crate::k8s::nodes::list(&conn.client).await?;
    let i = position(cluster, &nodes, node)?.ok_or("This node was not added by the app, so the app cannot remove it.")?;
    let leaving = &cluster.nodes[i];
    let (staying, ready) = controls_without(cluster, &nodes, i);
    let drain = crate::k8s::nodes::plan(&conn.client_once, node).await?;
    let volumes = crate::k8s::volumes::only_on(&conn.client, node).await?;
    let copied = crate::cluster::new_copies::copied_elsewhere(&conn.client, node, &volumes).await?;
    let plan = RemovalPlan {
        server: leaving.name.clone(),
        role: leaving.role,
        refused: refusal(leaving, staying, ready, drain.other_nodes),
        warning: weaker(leaving, staying),
        drain,
        volumes: volumes.into_iter().filter(|v| !copied.contains(&v.claim)).collect(),
        copied,
        next: None,
    };
    Ok((i, plan))
}

/// What removing this node means. It changes nothing.
#[tauri::command]
pub async fn plan_server_removal(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String) -> CmdResult<RemovalPlan> {
    let cluster = changeable(pool.inner(), &cluster_id).await?;
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let (i, mut plan) = removal(&conn, &cluster, &node).await?;
    let next = cluster.nodes.iter().enumerate().find(|(j, n)| *j != i && n.role == Role::Control);
    if let Some((_, next)) = next.filter(|_| conn.cluster.server_id.as_ref() == Some(&cluster.nodes[i].server_id)) {
        plan.next = Some(Next { server: next.name.clone(), deploys: access::ready_to_deploy(pool.inner(), &conn.cluster, &next.server_id).await? });
    }
    Ok(plan)
}

/// `typed`: the name of the server, as the person typed it. `start_empty`: the apps whose data
/// goes with it get an empty volume elsewhere. Returns the id of the change.
#[tauri::command]
pub async fn remove_cluster_server(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String, node: String, typed: String, start_empty: bool) -> CmdResult<String> {
    let pool = pool.inner();
    let cluster = changeable(pool, &cluster_id).await?;
    let conn = clusters.get(pool, &cluster_id).await?;
    let (i, plan) = removal(&conn, &cluster, &node).await?;
    if let Some(why) = plan.refused {
        return Err(why);
    }
    if typed.trim() != plan.server {
        return Err("Type the name of the server to confirm".to_string());
    }
    let mut change = without(cluster, i);
    if start_empty {
        change.lost_claims = serde_json::to_string(&crate::k8s::volumes::lost_claims(&conn.client, &node).await?).map_err(crate::error::map_err)?;
    }
    start_change(app, pool, change).await
}

/// Creates it, or takes it back, in the background.
fn work(app: AppHandle, pool: DbPool, setup: ClusterSetup, claim: Claim, take_back: bool) {
    tauri::async_runtime::spawn(async move {
        let (id, name) = (setup.id.clone(), setup.name.clone());
        let (cluster_id, changes, leaving) = (setup.cluster_id().to_string(), setup.adds_to.is_some(), setup.leaving);
        let teller = app.clone();
        let tell = Box::new(move |setup: &ClusterSetup| {
            let _ = teller.emit("cluster-setup", setup);
        });
        let result = async {
            let token = secrets::get_string(&token_account(&cluster_id))?.ok_or("The key to join this cluster is no longer in the keychain. It can only be taken back.");
            let token = if take_back || leaving { token.unwrap_or_else(|_| new_token()) } else { token? };
            let installation = Installation::open(pool.clone(), setup.clone(), token, claim.stop.clone(), crate::backup::copies_folder(&app), tell).await?;
            if take_back { installation.take_back().await } else { installation.run().await }
        }
        .await;
        if let Err(why) = &result {
            // It may have failed before the installation itself could say so.
            if let Ok(Some(mut now)) = repository::find(&pool, &id).await {
                if now.status == Status::Running {
                    now.status = Status::Stopped;
                    now.message = Some(why.clone());
                    let _ = repository::save(&pool, &now).await;
                    let _ = app.emit("cluster-setup", &now);
                }
            }
        }
        if take_back && !changes && result.is_ok() {
            let _ = secrets::delete(&token_account(&id));
        }
        let (action, done, failed) = match (changes, leaving, take_back) {
            (false, _, true) => ("take-back-cluster", "The cluster was removed from its servers.", "could not be taken back completely"),
            (false, _, false) => ("create-cluster", "The cluster is ready.", "stopped before it was ready"),
            (true, false, false) => ("add-servers", "The new servers are ready.", "did not get all new servers"),
            (true, false, true) => ("take-back-servers", "The new servers were removed again.", "could not remove the new servers completely"),
            (true, true, false) => ("remove-server", "The server was removed.", "still has the server that should leave"),
            (true, true, true) => ("keep-server", "The server stays.", "could not keep the server"),
        };
        audit::record(&pool, "cluster", &cluster_id, action, &name, None, &result).await;
        if changes && result.is_ok() {
            // The next call connects again, through the servers there are now.
            app.state::<crate::k8s::watch::SharedWatchManager>().stop(&cluster_id).await;
            app.state::<SharedClusterManager>().disconnect(&cluster_id).await;
        }
        drop(claim);
        match &result {
            Ok(()) => notify::send(&app, &name, done),
            Err(why) => notify::send(&app, &format!("{name} {failed}"), why),
        }
        // Only now can the next thing be started, or the list be read again.
        let _ = app.emit("cluster-setup-ended", &id);
    });
}

async fn unfinished(pool: &DbPool, id: &str) -> Result<ClusterSetup, String> {
    repository::find(pool, id).await?.filter(|setup| setup.status != Status::Done).ok_or_else(|| "This cluster is not being created".to_string())
}

async fn work_again(app: AppHandle, pool: &DbPool, setup: ClusterSetup, take_back: bool) -> CmdResult<()> {
    let servers: Vec<String> = setup.nodes.iter().map(|n| n.server_id.clone()).collect();
    nothing_in_the_way(pool, &servers).await?;
    let claim = Claim::new(&setup.id, servers)?;
    work(app, pool.clone(), setup, claim, take_back);
    Ok(())
}

#[tauri::command]
pub async fn continue_cluster_setup(app: AppHandle, pool: State<'_, DbPool>, id: String) -> CmdResult<()> {
    let setup = unfinished(pool.inner(), &id).await?;
    work_again(app, pool.inner(), setup, false).await
}

/// `typed`: the name of the cluster, as the person typed it.
#[tauri::command]
pub async fn take_back_cluster_setup(app: AppHandle, pool: State<'_, DbPool>, id: String, typed: String) -> CmdResult<()> {
    let setup = unfinished(pool.inner(), &id).await?;
    if typed.trim() != setup.name {
        return Err("Type the name of the cluster to confirm".to_string());
    }
    work_again(app, pool.inner(), setup, true).await
}

/// Stops after the step that runs now.
#[tauri::command]
pub async fn stop_cluster_setup(id: String) -> CmdResult<()> {
    if let Some(run) = busy().lock().map_err(|e| e.to_string())?.get(&id) {
        run.stop.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub async fn unfinished_clusters(pool: State<'_, DbPool>) -> CmdResult<Vec<ClusterSetup>> {
    repository::unfinished(pool.inner()).await
}

/// None once it was taken back.
#[tauri::command]
pub async fn cluster_setup(pool: State<'_, DbPool>, id: String) -> CmdResult<Option<ClusterSetup>> {
    repository::find(pool.inner(), &id).await
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/commands.rs"]
mod tests;
