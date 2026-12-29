//! How a gateway is at this moment.

use crate::vpn::gateway::remote::Remote;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Connected {
    /// The name in its certificate.
    pub device_id: String,
    /// Where it connects from.
    pub from: String,
    /// Its address in the VPN.
    pub address: String,
    /// Seconds since 1970
    pub since: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GatewayState {
    /// The server has no gateway with this id any more.
    pub gone: bool,
    pub running: bool,
    pub at_boot: bool,
    /// Seconds since 1970
    pub since: Option<i64>,
    /// The rules that limit what devices reach are loaded.
    pub rules: bool,
    /// `None` = OpenVPN did not say.
    pub connected: Option<Vec<Connected>>,
}

fn read(text: &str) -> GatewayState {
    let mut state = GatewayState::default();
    let mut connected = Vec::new();
    for line in text.lines() {
        if let Some(client) = line.strip_prefix("CLIENT_LIST,") {
            let fields: Vec<&str> = client.split(',').collect();
            // Somebody who has not proved who they are yet is listed as UNDEF.
            if let [name, from, address, _, _, _, _, since, ..] = fields[..] {
                if name != "UNDEF" {
                    connected.push(Connected { device_id: name.to_string(), from: from.to_string(), address: address.to_string(), since: since.parse().ok() });
                }
            }
        } else if line == "END" {
            state.connected = Some(std::mem::take(&mut connected));
        } else if let Some((key, value)) = line.split_once('=') {
            match key {
                "gone" => state.gone = true,
                "running" => state.running = true,
                "at_boot" => state.at_boot = true,
                "rules" => state.rules = true,
                "since" => state.since = value.parse().ok(),
                _ => {}
            }
        }
    }
    state
}

pub async fn state(remote: &Remote) -> Result<GatewayState, String> {
    let output = remote.ask(&remote.state_script()).await?;
    if output.status == "0" { Ok(read(&output.text)) } else { Err(format!("The gateway could not be looked at: {}", output.text)) }
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/gateway/state.rs"]
mod tests;
