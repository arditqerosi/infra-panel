//! Devices of a gateway. Each has its own certificate and its own file on the gateway: without
//! that file it is refused, so removing the file removes the device.

use crate::audit;
use crate::cluster::sharing::key::write_private;
use crate::db::DbPool;
use crate::events::Emit;
use crate::net::Net;
use crate::notify;
use crate::server::service;
use crate::vpn::gateway::install::{read_keys, Keys};
use crate::vpn::gateway::remote::Remote;
use crate::vpn::model::{first, Device, Gateway, GatewayStatus};
use crate::vpn::{config, pki, repository};
use std::net::Ipv4Addr;
use std::path::Path;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tauri::AppHandle;

/// Tells the screen that the list of a gateway changed. The payload is the id of the gateway.
const CHANGED: &str = "vpn-devices";
const TRY_AGAIN_EVERY: Duration = Duration::from_secs(5 * 60);
const LONGEST_NAME: usize = 60;

pub fn read_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    match name.chars().count() {
        0 => Err("Give the device a name, so that you know later which one to remove.".to_string()),
        length if length > LONGEST_NAME => Err(format!("The name can have at most {LONGEST_NAME} characters.")),
        _ => Ok(name.to_string()),
    }
}

/// The suggested name of its file. OpenVPN Connect shows it as the name of the connection.
pub fn file_name(gateway: &Gateway, device: &str) -> String {
    let clean: String = format!("{}-{device}", gateway.name).chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { '-' }).collect();
    format!("{clean}.ovpn")
}

fn free_address(range: &Net, used: &[String]) -> Option<Ipv4Addr> {
    let gateway = u32::from(first(range));
    // The last address of the range is for all of them at once.
    (1..=252).map(|n| Ipv4Addr::from(gateway + n)).find(|address| !used.contains(&address.to_string()))
}

static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);

/// One change at a time in the list of a gateway. A device that is removed while it is still being
/// added would otherwise get in after its removal, and be in no list.
async fn alone(gateway_id: &str) -> OwnedMutexGuard<()> {
    let lock = LOCKS.lock().await.entry(gateway_id.to_string()).or_default().clone();
    lock.lock_owned().await
}

async fn remote(pool: &DbPool, gateway: &Gateway) -> Result<Remote, String> {
    Ok(Remote::new(service::find(pool, &gateway.server_id).await?, &gateway.id))
}

/// Makes the device and lets it in. Returns its file, which exists nowhere else.
async fn create(pool: &DbPool, gateway: &Gateway, keys: &Keys, name: String) -> Result<(Device, String), String> {
    let used: Vec<String> = repository::devices(pool, &gateway.id).await?.into_iter().map(|device| device.address).collect();
    let address = free_address(&gateway.net()?, &used).ok_or("This gateway has no free address left. Remove a device first.")?;
    let id = uuid::Uuid::new_v4().to_string();
    let signed = pki::device(&keys.ca_key, &id)?;
    let device = Device {
        id,
        gateway_id: gateway.id.clone(),
        name,
        address: address.to_string(),
        expires_at: signed.ends.clone(),
        removing: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    repository::insert_device(pool, &device).await?;
    if let Err(e) = remote(pool, gateway).await?.let_in(&device).await {
        // The answer may have been lost after the gateway took it.
        let _ = take_off(pool, gateway, &device).await;
        return Err(e);
    }
    Ok((device, config::profile(gateway, &signed, &keys.tls_crypt)))
}

async fn ready(pool: &DbPool, gateway_id: &str) -> Result<(Gateway, Keys), String> {
    let gateway = repository::find(pool, gateway_id).await?;
    if gateway.status != GatewayStatus::Ready {
        return Err("The gateway is not ready".to_string());
    }
    let keys = read_keys(gateway_id)?;
    Ok((gateway, keys))
}

pub async fn add(pool: &DbPool, gateway_id: &str, name: String, path: &Path) -> Result<Device, String> {
    let _alone = alone(gateway_id).await;
    let (gateway, keys) = ready(pool, gateway_id).await?;
    let (device, profile) = create(pool, &gateway, &keys, name).await?;
    if let Err(e) = write_private(path, &profile) {
        // Nobody has its key, so it is of no use.
        let left = take_off(pool, &gateway, &device).await.err().map(|e| format!(" The device is still in the list: {e}")).unwrap_or_default();
        return Err(format!("The file could not be saved, so the device was not added. {e}{left}"));
    }
    Ok(device)
}

/// A new certificate for the same device. The old one works until its last day.
pub async fn renew(pool: &DbPool, device: &Device, path: &Path) -> Result<(), String> {
    let (gateway, keys) = ready(pool, &device.gateway_id).await?;
    let signed = pki::device(&keys.ca_key, &device.id)?;
    write_private(path, &config::profile(&gateway, &signed, &keys.tls_crypt))?;
    repository::set_device_end(pool, &device.id, &signed.ends).await
}

/// Until the gateway has confirmed it, the device stays in the list as "not removed yet".
pub async fn remove(pool: &DbPool, gateway: &Gateway, device: &Device) -> Result<(), String> {
    let _alone = alone(&gateway.id).await;
    take_off(pool, gateway, device).await
}

/// Puts all devices back on the list of the gateway, except those that are to be removed.
pub async fn let_all_in(pool: &DbPool, remote: &Remote, gateway_id: &str) -> Result<(), String> {
    let _alone = alone(gateway_id).await;
    for device in repository::devices(pool, gateway_id).await?.iter().filter(|device| !device.removing) {
        remote.let_in(device).await?;
    }
    Ok(())
}

async fn take_off(pool: &DbPool, gateway: &Gateway, device: &Device) -> Result<(), String> {
    repository::set_device_removing(pool, &device.id).await?;
    remote(pool, gateway).await?.shut_out(&device.id).await?;
    repository::delete_device(pool, &device.id).await
}

pub async fn remove_and_record(pool: &DbPool, app: &impl Emit, device: &Device) -> Result<(), String> {
    let gateway = repository::find(pool, &device.gateway_id).await?;
    let result = remove(pool, &gateway, device).await;
    audit::record(pool, "server", &gateway.server_id, "remove-vpn-device", &gateway.name, Some(device.name.clone()), &result).await;
    app.emit_json(CHANGED, serde_json::json!(gateway.id));
    result
}

/// A lost device must not stay in only because the server did not answer at that moment.
pub async fn watch(app: AppHandle, pool: DbPool) {
    loop {
        for device in repository::devices_to_remove(&pool).await.unwrap_or_default() {
            let Ok(gateway) = repository::find(&pool, &device.gateway_id).await else { continue };
            if remove(&pool, &gateway, &device).await.is_ok() {
                audit::record(&pool, "server", &gateway.server_id, "remove-vpn-device", &gateway.name, Some(device.name.clone()), &Ok::<_, String>(())).await;
                app.emit_json(CHANGED, serde_json::json!(gateway.id));
                notify::send(&app, "VPN device removed", &format!("{} can no longer connect to {}.", device.name, gateway.name));
            }
        }
        tokio::time::sleep(TRY_AGAIN_EVERY).await;
    }
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/devices.rs"]
mod tests;
