//! Installs and removes a gateway in the background, and tells how far it is.

use crate::audit;
use crate::db::DbPool;
use crate::events::Emit;
use crate::net::Net;
use crate::secrets;
use crate::server::model::Server;
use crate::server::runs::{Run, Runs, Status};
use crate::server::security::Level;
use crate::server::service;
use crate::vpn::gateway::check::check;
use crate::vpn::gateway::remote::Remote;
use crate::vpn::gateway::state::state;
use crate::vpn::model::{Gateway, GatewayStatus, Plan};
use crate::vpn::{devices, pki, repository};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GatewayRun {
    pub server_id: String,
    pub status: Status,
    /// It takes the gateway away.
    pub removes: bool,
    pub log: String,
    /// It only renews the certificate of the server.
    pub renews: bool,
    /// How it ended.
    pub message: Option<String>,
}

impl Run for GatewayRun {
    const EVENT: &'static str = "vpn-run";
    fn server_id(&self) -> &str {
        &self.server_id
    }
    fn status(&self) -> Status {
        self.status
    }
}

pub static RUNS: LazyLock<Runs<GatewayRun>> = LazyLock::new(Runs::new);

/// Servers with a short change that has no log of its own.
static CHANGING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Holds a server for a short change, until it is dropped.
pub struct Changing(String);

impl Changing {
    /// None when something already goes on there. An installation claims the server first and looks
    /// here afterwards, so that one of the two always gives way.
    pub fn start(server_id: &str) -> Option<Self> {
        if !CHANGING.lock().ok()?.insert(server_id.to_string()) {
            return None;
        }
        let held = Self(server_id.to_string());
        if RUNS.is_running(server_id) { None } else { Some(held) }
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        if let Ok(mut changing) = CHANGING.lock() {
            changing.remove(&self.0);
        }
    }
}

pub fn is_changing(server_id: &str) -> bool {
    CHANGING.lock().is_ok_and(|changing| changing.contains(server_id))
}

pub fn is_busy(server_id: &str) -> bool {
    RUNS.is_running(server_id) || is_changing(server_id)
}

/// False when something already goes on there.
pub fn claim(server_id: &str, removes: bool) -> bool {
    RUNS.claim(GatewayRun { server_id: server_id.to_string(), status: Status::Running, removes, renews: false, log: String::new(), message: None })
}

pub fn log(app: &impl Emit, server_id: &str, line: &str) {
    let time = chrono::Local::now().format("%H:%M:%S");
    RUNS.update(app, server_id, |run| run.log.push_str(&format!("{time}  {}\n", line.trim_end().replace('\n', "\n          "))));
}

pub fn end(app: &impl Emit, server_id: &str, result: &Result<String, String>) {
    RUNS.update(app, server_id, |run| {
        run.status = if result.is_ok() { Status::Success } else { Status::Failed };
        run.message = Some(result.clone().unwrap_or_else(|e| e));
    });
}

pub fn ca_account(gateway_id: &str) -> String {
    format!("vpn:{gateway_id}:ca-key")
}

pub fn tls_crypt_account(gateway_id: &str) -> String {
    format!("vpn:{gateway_id}:tls-crypt")
}

pub struct Keys {
    pub ca_key: String,
    pub tls_crypt: String,
}

fn save(account: &str, value: &str) -> Result<(), String> {
    secrets::set(account, value.as_bytes())?;
    let kept = secrets::get_string(account)?.is_some_and(|kept| kept == value);
    if kept { Ok(()) } else { Err("The keychain did not keep the signing key. Nothing was installed.".to_string()) }
}

pub fn save_keys(gateway_id: &str, keys: &Keys) -> Result<(), String> {
    save(&ca_account(gateway_id), &keys.ca_key)?;
    save(&tls_crypt_account(gateway_id), &keys.tls_crypt)
}

pub fn read_keys(gateway_id: &str) -> Result<Keys, String> {
    let read = |account: String| secrets::get_string(&account)?.ok_or_else(|| "The signing key of this gateway is not in the keychain of this computer.".to_string());
    Ok(Keys { ca_key: read(ca_account(gateway_id))?, tls_crypt: read(tls_crypt_account(gateway_id))? })
}

/// The record first: a key without a gateway does no harm, a gateway without its key does.
pub async fn forget(pool: &DbPool, gateway_id: &str) -> Result<(), String> {
    repository::delete(pool, gateway_id).await?;
    let left: Vec<String> = [ca_account(gateway_id), tls_crypt_account(gateway_id)]
        .into_iter()
        .filter_map(|account| secrets::delete(&account).err().map(|e| format!("{account} ({e})")))
        .collect();
    if left.is_empty() { Ok(()) } else { Err(format!("The gateway is deleted from the app, but these entries stayed in the keychain. Delete them yourself: {}", left.join(", "))) }
}

/// Everything on the server. Returns when the certificate of the server ends.
pub async fn put(remote: &Remote, gateway: &Gateway, keys: &Keys, tell: impl Fn(&str)) -> Result<String, String> {
    tell("Installing openvpn and nftables");
    remote.packages().await?;
    let server = pki::server(&keys.ca_key)?;
    tell("Writing the settings of OpenVPN");
    remote.settings(gateway, &server, &keys.tls_crypt).await?;
    tell("Loading the firewall rules");
    remote.firewall(gateway).await?;
    tell("Starting OpenVPN");
    remote.start(gateway).await?;
    remote.uses(&server).await?;
    tell(&format!("OpenVPN runs and listens on UDP {}", gateway.port));
    Ok(server.ends)
}

/// Between the check in the wizard and now something may have changed.
async fn check_again(server: &Server, plan: &Plan, taken: &[Net]) -> Result<(), String> {
    let session = service::ssh_session_long_lived(server).await?;
    let found = check(&session, server, plan, taken).await?;
    let bad: Vec<String> = found.findings.into_iter().filter(|f| f.level == Level::Bad).map(|f| f.detail).collect();
    if bad.is_empty() { Ok(()) } else { Err(bad.join("\n")) }
}

/// Only a server that passes on traffic had this changed.
fn still_forwards(gateway: &Gateway) -> &'static str {
    if gateway.routes.is_empty() { "" } else { " It may go on passing on traffic between networks (net.ipv4.ip_forward) until it restarts." }
}

/// `first`: what was checked, when nothing was put on the server yet. Without it the gateway may
/// have worked before, so a failure takes nothing away.
pub async fn install(pool: &DbPool, app: &impl Emit, server: &Server, gateway: &Gateway, keys: &Keys, first: Option<(Plan, Vec<Net>)>) -> Result<String, String> {
    let tell = |line: &str| log(app, &server.id, line);
    let goes_on = first.is_none();
    if let Some((plan, taken)) = first {
        tell("The signing key is saved in the keychain, and was read back");
        if let Err(e) = check_again(server, &plan, &taken).await {
            tell(&e);
            forget(pool, &gateway.id).await?;
            return Err(format!("Nothing was changed on {}. {e}", server.name));
        }
    }
    let remote = Remote::new(server.clone(), &gateway.id);
    let done = match put(&remote, gateway, keys, tell).await {
        Ok(ends) => match repository::set_certificate_end(pool, &gateway.id, &ends).await {
            // A removal that was cut off may have taken them off the server.
            Ok(()) if goes_on => devices::let_all_in(pool, &remote, &gateway.id).await,
            other => other,
        },
        Err(e) => Err(e),
    };
    let Err(why) = done else {
        repository::set_status(pool, &gateway.id, GatewayStatus::Ready, None).await?;
        return Ok("The gateway runs, and starts with the server.".to_string());
    };
    tell(&why);
    if goes_on {
        repository::set_status(pool, &gateway.id, GatewayStatus::Failed, Some(&why)).await?;
        return Err(why);
    }
    tell("Taking back what was added");
    match remote.remove().await {
        Ok(()) => {
            tell("Settings, firewall rules and the open port are removed. Installed packages stay.");
            forget(pool, &gateway.id).await?;
            Err(format!("{} is as it was before, except for the installed packages.{} {why}", server.name, still_forwards(gateway)))
        }
        Err(e) => {
            tell(&e);
            let message = format!("{why}\nIt could not be taken back either: {e}");
            repository::set_status(pool, &gateway.id, GatewayStatus::Failed, Some(&message)).await?;
            Err(message)
        }
    }
}

/// Only what the certificate needs. Devices and ports stay as they are on the server: another
/// computer may have changed them, and a removed device must not come back.
pub async fn renew(pool: &DbPool, app: &impl Emit, server: &Server, gateway: &Gateway, keys: &Keys) -> Result<String, String> {
    RUNS.update(app, &server.id, |run| run.renews = true);
    let tell = |line: &str| log(app, &server.id, line);
    let remote = Remote::new(server.clone(), &gateway.id);
    let done = async {
        let signed = pki::server(&keys.ca_key)?;
        tell("Writing a new certificate");
        remote.settings(gateway, &signed, &keys.tls_crypt).await?;
        tell("Starting OpenVPN again");
        remote.start(gateway).await?;
        remote.uses(&signed).await?;
        repository::set_certificate_end(pool, &gateway.id, &signed.ends).await
    };
    let done = done.await;
    if let Err(e) = &done {
        tell(e);
    }
    done.map(|()| "The certificate of the server is renewed, and the VPN runs.".to_string())
}

pub async fn remove(pool: &DbPool, app: &impl Emit, server: &Server, gateway: &Gateway) -> Result<String, String> {
    log(app, &server.id, "Stopping the VPN and removing what the app added");
    let remote = Remote::new(server.clone(), &gateway.id);
    let removed = match state(&remote).await {
        Ok(found) => remote.remove().await.map(|()| found.gone),
        Err(e) => Err(e),
    };
    let was_gone = match removed {
        Ok(was_gone) => was_gone,
        Err(e) => {
            log(app, &server.id, &e);
            let message = format!("The gateway is not removed: {e}");
            repository::set_status(pool, &gateway.id, GatewayStatus::Failed, Some(&message)).await?;
            return Err(message);
        }
    };
    log(app, &server.id, if was_gone { "The server does not have this gateway" } else { "Removed" });
    forget(pool, &gateway.id).await?;
    if was_gone {
        return Ok(format!("{} did not have this gateway any more, so only the app has forgotten it. If the address of {} now leads to another machine, the old one may still let the devices in.", server.name, server.name));
    }
    Ok(format!("The gateway is removed. The packages openvpn and nftables stay on the server.{}", still_forwards(gateway)))
}

/// Writes down how it ended, for the audit log and the screen.
pub async fn finish(pool: &DbPool, app: &impl Emit, server: &Server, action: &str, result: &Result<String, String>) {
    audit::record(pool, "server", &server.id, action, &server.name, result.as_ref().ok().cloned(), result).await;
    end(app, &server.id, result);
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/gateway/install.rs"]
mod tests;
