use crate::audit;
use crate::cluster::setup::check::{self, ChosenServer};
use crate::cluster::setup::config::{firewall_table, k3s_config, HIDDEN_TOKEN, K3S_VERSION};
use crate::cluster::setup::install::Installation;
use crate::cluster::setup::network::{Kind, Role};
use crate::cluster::setup::repository::{self, ClusterSetup, NodeState, SetupNode, Status};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::notify;
use crate::secrets;
use crate::server::{service, upkeep};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, State};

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
struct Claim {
    id: String,
    stop: Arc<AtomicBool>,
}

impl Claim {
    fn new(id: &str, servers: Vec<String>) -> Result<Self, String> {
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
async fn nothing_in_the_way(pool: &DbPool, servers: &[String]) -> Result<(), String> {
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
    let mut nodes = Vec::new();
    for server in checked.servers {
        nodes.push(SetupNode {
            address: server.address.ok_or_else(|| format!("{} has no usable address", server.name))?,
            server_id: server.server_id,
            name: server.name,
            role: server.role,
            state: NodeState::Waiting,
            detail: String::new(),
            started: false,
            was_ready: false,
        });
    }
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

/// Creates it, or takes it back, in the background.
fn work(app: AppHandle, pool: DbPool, setup: ClusterSetup, claim: Claim, take_back: bool) {
    tauri::async_runtime::spawn(async move {
        let (id, name) = (setup.id.clone(), setup.name.clone());
        let teller = app.clone();
        let tell = Box::new(move |setup: &ClusterSetup| {
            let _ = teller.emit("cluster-setup", setup);
        });
        let result = async {
            let token = secrets::get_string(&token_account(&id))?.ok_or("The key to join this cluster is no longer in the keychain. It can only be taken back.");
            let token = if take_back { token.unwrap_or_else(|_| new_token()) } else { token? };
            let installation = Installation::open(pool.clone(), setup.clone(), token, claim.stop.clone(), tell).await?;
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
        if take_back && result.is_ok() {
            let _ = secrets::delete(&token_account(&id));
        }
        let (action, done, failed) = if take_back {
            ("take-back-cluster", "The servers are as before.", "could not be taken back completely")
        } else {
            ("create-cluster", "The cluster is ready.", "stopped before it was ready")
        };
        audit::record(&pool, "cluster", &id, action, &name, None, &result).await;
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
