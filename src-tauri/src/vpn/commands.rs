use crate::audit;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::files::ask_save_path;
use crate::net::Net;
use crate::secrets;
use crate::server::model::Server;
use crate::server::{service, upkeep};
use crate::vpn::client::{self, ConnectionTest, Program, ThisComputer};
use crate::vpn::gateway::check::{self, GatewayCheck, ShownFile};
use crate::vpn::gateway::install::{self, Changing, GatewayRun, Keys, RUNS};
use crate::vpn::gateway::remote::Remote;
use crate::vpn::gateway::state::{self, GatewayState};
use crate::vpn::model::{Device, Gateway, GatewayStatus, Plan, WantedGateway};
use crate::vpn::{config, devices, domain, firewall, pki, repository};
use tauri::{AppHandle, State};

const NO_KEYCHAIN: &str = "The keychain of this computer cannot be used. The key that lets devices in must be kept there, so the app does not create a gateway without it.";

const CHANGES: &str = "The VPN gateway of this server is being changed";

#[tauri::command]
pub async fn list_vpn_gateways(pool: State<'_, DbPool>) -> CmdResult<Vec<Gateway>> {
    repository::list(pool.inner()).await
}

async fn ranges(pool: &DbPool) -> Result<Vec<Net>, String> {
    Ok(repository::list(pool).await?.iter().filter_map(|gateway| gateway.net().ok()).collect())
}

#[tauri::command]
pub async fn check_vpn_server(pool: State<'_, DbPool>, wanted: WantedGateway) -> CmdResult<GatewayCheck> {
    let plan = wanted.read()?;
    if !secrets::available() {
        return Err(NO_KEYCHAIN.to_string());
    }
    let server = service::find(pool.inner(), &wanted.server_id).await?;
    let session = service::ssh_session_long_lived(&server).await?;
    let mut found = check::check(&session, &server, &plan, &ranges(pool.inner()).await?).await?;
    if let Some(subnet) = &found.subnet {
        let gateway = new_gateway(&server, &plan, subnet.clone(), String::new());
        found.files = vec![
            ShownFile { path: format!("{}.conf", config::FILES), text: config::server_conf(&gateway)? },
            ShownFile { path: format!("{}/firewall.nft", config::FILES), text: firewall::table(&gateway)? },
        ];
    }
    Ok(found)
}

fn new_gateway(server: &Server, plan: &Plan, subnet: String, ca_cert: String) -> Gateway {
    Gateway {
        id: uuid::Uuid::new_v4().to_string(),
        server_id: server.id.clone(),
        name: server.name.clone(),
        endpoint: plan.endpoint.clone(),
        port: plan.port,
        subnet,
        routes: plan.routes.iter().map(Net::to_string).collect(),
        open_ports: Vec::new(),
        status: GatewayStatus::Installing,
        message: None,
        ca_cert,
        server_cert_expires_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

/// Holds the server for the time of the work. A deploy looks for it after it was recorded, so one
/// of the two gives way.
async fn hold(pool: &DbPool, server: &Server, removes: bool) -> Result<(), String> {
    if let Some(what) = upkeep::doing(&server.id) {
        return Err(what.to_string());
    }
    if !install::claim(&server.id, removes) {
        return Err(CHANGES.to_string());
    }
    if install::is_changing(&server.id) {
        RUNS.release(&server.id);
        return Err(CHANGES.to_string());
    }
    match upkeep::in_the_way(pool, &server.id).await {
        Ok(None) => Ok(()),
        Ok(Some(why)) | Err(why) => {
            RUNS.release(&server.id);
            Err(why)
        }
    }
}

async fn create(pool: &DbPool, server: &Server, plan: &Plan) -> Result<(Gateway, Keys), String> {
    if repository::of_server(pool, &server.id).await?.is_some() {
        return Err("This server already has a gateway".to_string());
    }
    if !secrets::available() {
        return Err(NO_KEYCHAIN.to_string());
    }
    let subnet = plan.subnet.ok_or("Check the server first: the range for the devices is not chosen yet.")?;
    let ca = pki::new_ca()?;
    let keys = Keys { ca_key: ca.key, tls_crypt: pki::new_tls_crypt()? };
    let gateway = new_gateway(server, plan, subnet.to_string(), ca.cert);
    let saved = match install::save_keys(&gateway.id, &keys) {
        Ok(()) => repository::insert(pool, &gateway).await,
        Err(e) => Err(e),
    };
    if let Err(e) = saved {
        let _ = install::forget(pool, &gateway.id).await;
        return Err(e);
    }
    Ok((gateway, keys))
}

/// Returns once it runs in the background. Every change arrives as `vpn-run`.
#[tauri::command]
pub async fn install_vpn_gateway(app: AppHandle, pool: State<'_, DbPool>, wanted: WantedGateway) -> CmdResult<Gateway> {
    let plan = wanted.read()?;
    let server = service::find(pool.inner(), &wanted.server_id).await?;
    hold(pool.inner(), &server, false).await?;
    let made = match ranges(pool.inner()).await {
        Ok(taken) => create(pool.inner(), &server, &plan).await.map(|made| (made, taken)),
        Err(e) => Err(e),
    };
    let ((gateway, keys), taken) = match made {
        Ok(made) => made,
        Err(e) => {
            RUNS.release(&server.id);
            return Err(e);
        }
    };
    let (pool, answer) = (pool.inner().clone(), gateway.clone());
    tauri::async_runtime::spawn(async move {
        let result = install::install(&pool, &app, &server, &gateway, &keys, Some((plan, taken))).await;
        install::finish(&pool, &app, &server, "install-vpn-gateway", &result).await;
    });
    Ok(answer)
}

/// Goes on with an installation that stopped halfway.
#[tauri::command]
pub async fn continue_vpn_gateway(app: AppHandle, pool: State<'_, DbPool>, gateway_id: String) -> CmdResult<()> {
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    if gateway.status != GatewayStatus::Failed {
        return Err("There is nothing to go on with".to_string());
    }
    let keys = install::read_keys(&gateway_id)?;
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    hold(pool.inner(), &server, false).await?;
    if let Err(e) = repository::set_status(pool.inner(), &gateway_id, GatewayStatus::Installing, None).await {
        RUNS.release(&server.id);
        return Err(e);
    }
    let pool = pool.inner().clone();
    tauri::async_runtime::spawn(async move {
        let result = install::install(&pool, &app, &server, &gateway, &keys, None).await;
        install::finish(&pool, &app, &server, "install-vpn-gateway", &result).await;
    });
    Ok(())
}

/// A new certificate for the server of a gateway that is ready. Devices are cut off for a moment,
/// and their files stay valid. It stays "ready" also when this fails.
#[tauri::command]
pub async fn renew_vpn_gateway(app: AppHandle, pool: State<'_, DbPool>, gateway_id: String) -> CmdResult<()> {
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    if gateway.status != GatewayStatus::Ready {
        return Err("The gateway is not ready".to_string());
    }
    let keys = install::read_keys(&gateway_id)?;
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    hold(pool.inner(), &server, false).await?;
    let pool = pool.inner().clone();
    tauri::async_runtime::spawn(async move {
        let result = install::renew(&pool, &app, &server, &gateway, &keys).await;
        install::finish(&pool, &app, &server, "renew-vpn-gateway", &result).await;
    });
    Ok(())
}

/// The installation or removal that goes on, or the last one since the app was opened.
#[tauri::command]
pub async fn vpn_run(server_id: String) -> CmdResult<Option<GatewayRun>> {
    Ok(RUNS.known(&server_id))
}

#[tauri::command]
pub async fn vpn_gateway_state(pool: State<'_, DbPool>, gateway_id: String) -> CmdResult<GatewayState> {
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    state::state(&Remote::new(server, &gateway_id)).await
}

/// While it is not certain which list the server has, the app shows the ports of both: one that
/// may be open must not look closed.
async fn set_ports(pool: &DbPool, server: &Server, gateway: &mut Gateway, ports: Vec<u16>) -> Result<(), String> {
    let before = std::mem::replace(&mut gateway.open_ports, ports.clone());
    let mut both = [before.clone(), ports].concat();
    both.sort_unstable();
    both.dedup();
    repository::set_open_ports(pool, &gateway.id, &both).await?;
    let remote = Remote::new(server.clone(), &gateway.id);
    if let Err(why) = remote.firewall(gateway).await {
        gateway.open_ports = before;
        return Err(match remote.firewall(gateway).await {
            Ok(()) => {
                repository::set_open_ports(pool, &gateway.id, &gateway.open_ports).await?;
                format!("Nothing was changed. {why}")
            }
            Err(e) => format!("It is not certain which ports are open now. The list shows all that may be. {why}\nThe earlier ports could not be set again: {e}"),
        });
    }
    repository::set_open_ports(pool, &gateway.id, &gateway.open_ports).await
}

/// For a short change of a gateway that is ready.
fn hold_shortly(server_id: &str) -> Result<Changing, String> {
    if let Some(what) = upkeep::doing(server_id) {
        return Err(what.to_string());
    }
    Changing::start(server_id).ok_or_else(|| CHANGES.to_string())
}

/// Which ports of the gateway devices reach besides 80 and 443.
#[tauri::command]
pub async fn change_vpn_ports(pool: State<'_, DbPool>, gateway_id: String, ports: Vec<u16>) -> CmdResult<Gateway> {
    let mut gateway = repository::find(pool.inner(), &gateway_id).await?;
    if gateway.status != GatewayStatus::Ready {
        return Err("The gateway is not ready".to_string());
    }
    if ports.contains(&0) {
        return Err("A port is a number between 1 and 65535".to_string());
    }
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    let mut ports: Vec<u16> = ports.into_iter().filter(|port| !matches!(port, 80 | 443)).collect();
    ports.sort_unstable();
    ports.dedup();
    if ports.len() > firewall::MOST_OPEN_PORTS {
        return Err(format!("At most {} more ports can be open", firewall::MOST_OPEN_PORTS));
    }
    let _held = hold_shortly(&server.id)?;
    let detail = format!("open besides 80 and 443: {ports:?}");
    let result = set_ports(pool.inner(), &server, &mut gateway, ports).await;
    audit::record(pool.inner(), "server", &server.id, "change-vpn-ports", &server.name, Some(detail), &result).await;
    result.map(|()| gateway)
}

/// For a gateway that stopped, or lost its firewall rules. Unlike an installation that fails, it
/// takes nothing away.
#[tauri::command]
pub async fn start_vpn_gateway(pool: State<'_, DbPool>, gateway_id: String) -> CmdResult<()> {
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    if gateway.status != GatewayStatus::Ready {
        return Err("The gateway is not ready".to_string());
    }
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    let _held = hold_shortly(&server.id)?;
    let remote = Remote::new(server.clone(), &gateway.id);
    let result = match remote.firewall(&gateway).await {
        Ok(()) => remote.start(&gateway).await,
        Err(e) => Err(e),
    };
    audit::record(pool.inner(), "server", &server.id, "start-vpn-gateway", &server.name, None, &result).await;
    result
}

/// `forget`: the server is lost, so only what this computer knows about the gateway is deleted.
#[tauri::command]
pub async fn remove_vpn_gateway(app: AppHandle, pool: State<'_, DbPool>, gateway_id: String, forget: bool) -> CmdResult<()> {
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    if forget {
        if let Some(what) = upkeep::doing(&server.id) {
            return Err(what.to_string());
        }
        // The way back for these names would be lost with it, and it works without the server.
        let changed: Vec<String> = domain::repository::list(pool.inner()).await?.into_iter().filter(|domain| domain.gateway_id == gateway_id && domain.dns_before.is_some()).map(|domain| domain.domain).collect();
        if !changed.is_empty() {
            return Err(format!("The app keeps the old DNS records of {}. Put them back on the page of each domain first, or take the domain off the list there.", changed.join(", ")));
        }
        let result = install::forget(pool.inner(), &gateway_id).await;
        audit::record(pool.inner(), "server", &server.id, "forget-vpn-gateway", &server.name, None, &result).await;
        return result;
    }
    let private: Vec<String> = domain::repository::list(pool.inner()).await?.into_iter().filter(|domain| domain.gateway_id == gateway_id).map(|domain| domain.domain).collect();
    if !private.is_empty() {
        return Err(format!("These domains are on the Domains list of this gateway: {}. A private one could not be opened by anybody without it. Make them public again, then take them off the list.", private.join(", ")));
    }
    hold(pool.inner(), &server, true).await?;
    if let Err(e) = repository::set_status(pool.inner(), &gateway_id, GatewayStatus::Removing, None).await {
        RUNS.release(&server.id);
        return Err(e);
    }
    let pool = pool.inner().clone();
    tauri::async_runtime::spawn(async move {
        let result = install::remove(&pool, &app, &server, &gateway).await;
        install::finish(&pool, &app, &server, "remove-vpn-gateway", &result).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn list_vpn_devices(pool: State<'_, DbPool>, gateway_id: String) -> CmdResult<Vec<Device>> {
    repository::devices(pool.inner(), &gateway_id).await
}

/// Asks where to save the file of the device before anything is made. The file goes straight to
/// the disk: its key never reaches the window. `None` = the dialog was closed.
#[tauri::command]
pub async fn add_vpn_device(app: AppHandle, pool: State<'_, DbPool>, gateway_id: String, name: String) -> CmdResult<Option<Device>> {
    let name = devices::read_name(&name)?;
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    let Some(path) = ask_save_path(&app, &devices::file_name(&gateway, &name)).await? else { return Ok(None) };
    let result = devices::add(pool.inner(), &gateway_id, name.clone(), &path).await;
    audit::record(pool.inner(), "server", &gateway.server_id, "add-vpn-device", &gateway.name, Some(name), &result).await;
    result.map(Some)
}

/// False when the dialog was closed.
#[tauri::command]
pub async fn renew_vpn_device(app: AppHandle, pool: State<'_, DbPool>, device_id: String) -> CmdResult<bool> {
    let device = repository::device(pool.inner(), &device_id).await?;
    if device.removing {
        return Err("This device is being removed".to_string());
    }
    let gateway = repository::find(pool.inner(), &device.gateway_id).await?;
    let Some(path) = ask_save_path(&app, &devices::file_name(&gateway, &device.name)).await? else { return Ok(false) };
    let result = devices::renew(pool.inner(), &device, &path).await;
    audit::record(pool.inner(), "server", &gateway.server_id, "renew-vpn-device", &gateway.name, Some(device.name), &result).await;
    result.map(|()| true)
}

#[tauri::command]
pub async fn revoke_vpn_device(app: AppHandle, pool: State<'_, DbPool>, device_id: String) -> CmdResult<()> {
    let device = repository::device(pool.inner(), &device_id).await?;
    devices::remove_and_record(pool.inner(), &app, &device).await
}

/// Which VPN programs this computer has. The app installs none.
#[tauri::command]
pub async fn vpn_this_computer() -> CmdResult<ThisComputer> {
    Ok(client::this_computer().await)
}

#[tauri::command]
pub async fn open_vpn_program(program: Program) -> CmdResult<()> {
    client::open(program, None).await
}

async fn add_and_open(app: &AppHandle, pool: &DbPool, gateway: &Gateway, name: String, program: Program) -> Result<Device, String> {
    let path = client::place_for_file(&crate::data_dir(app), &devices::file_name(gateway, &name))?;
    let device = devices::add(pool, &gateway.id, name, &path).await?;
    client::belongs_to(&device.id, &path);
    if let Err(e) = client::open(program, Some(&path)).await {
        // Nobody has its key, so it is of no use.
        let left = devices::remove(pool, gateway, &device).await.err().map(|e| format!(" The device is still in the list: {e}")).unwrap_or_default();
        return Err(format!("The device was not added. {e}{left}"));
    }
    Ok(device)
}

/// Adds this computer as a device, and gives its file to the program that connects.
#[tauri::command]
pub async fn connect_vpn_here(app: AppHandle, pool: State<'_, DbPool>, gateway_id: String, name: String, program: Program) -> CmdResult<Device> {
    let name = devices::read_name(&name)?;
    let gateway = repository::find(pool.inner(), &gateway_id).await?;
    let result = add_and_open(&app, pool.inner(), &gateway, name.clone(), program).await;
    audit::record(pool.inner(), "server", &gateway.server_id, "add-vpn-device", &gateway.name, Some(name), &result).await;
    result
}

/// For a file that was not taken: a new one for the same device.
#[tauri::command]
pub async fn hand_over_vpn_file(app: AppHandle, pool: State<'_, DbPool>, device_id: String, program: Program) -> CmdResult<()> {
    let device = repository::device(pool.inner(), &device_id).await?;
    if device.removing {
        return Err("This device is being removed".to_string());
    }
    let gateway = repository::find(pool.inner(), &device.gateway_id).await?;
    let path = client::place_for_file(&crate::data_dir(&app), &devices::file_name(&gateway, &device.name))?;
    let result = match devices::renew(pool.inner(), &device, &path).await {
        Ok(()) => {
            client::belongs_to(&device.id, &path);
            client::open(program, Some(&path)).await
        }
        Err(e) => Err(e),
    };
    audit::record(pool.inner(), "server", &gateway.server_id, "renew-vpn-device", &gateway.name, Some(device.name), &result).await;
    result
}

/// `waiting`: asks the gateway only when this computer already has its address in the VPN, so
/// that it can be called again and again.
#[tauri::command]
pub async fn test_vpn_connection(pool: State<'_, DbPool>, device_id: String, waiting: bool) -> CmdResult<ConnectionTest> {
    let device = repository::device(pool.inner(), &device_id).await?;
    let gateway = repository::find(pool.inner(), &device.gateway_id).await?;
    let found = client::look(&gateway, &device).await?;
    if waiting && !found.reached {
        return Ok(found);
    }
    let server = service::find(pool.inner(), &gateway.server_id).await?;
    let answer = state::state(&Remote::new(server, &gateway.id)).await.map(|state| state.connected);
    // The answer took a while, and this side may have changed since.
    let found = client::look(&gateway, &device).await?.with_gateway(&device, answer);
    if found.connected {
        client::clear_file_of(&device.id);
    }
    Ok(found)
}
