use crate::net::Net;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum GatewayStatus {
    Installing,
    Ready,
    Removing,
    /// It stopped halfway. `message` says why, and it can be continued or removed.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gateway {
    pub id: String,
    pub server_id: String,
    /// The name of the server.
    pub name: String,
    /// Where devices connect to: an address or a name.
    pub endpoint: String,
    pub port: u16,
    /// The addresses of the devices, always a /24. The gateway has the first one.
    pub subnet: String,
    /// Private networks behind the gateway.
    pub routes: Vec<String>,
    /// Ports of the gateway besides 80 and 443 that devices may reach.
    pub open_ports: Vec<u16>,
    pub status: GatewayStatus,
    pub message: Option<String>,
    #[serde(skip)]
    pub ca_cert: String,
    pub server_cert_expires_at: Option<String>,
    pub created_at: String,
}

impl Gateway {
    pub fn net(&self) -> Result<Net, String> {
        Net::parse(&self.subnet).filter(|net| net.bits == 24).ok_or_else(|| format!("{} is not a range for devices", self.subnet))
    }

    pub fn address(&self) -> Result<Ipv4Addr, String> {
        Ok(first(&self.net()?))
    }

    pub fn route_nets(&self) -> Result<Vec<Net>, String> {
        self.routes.iter().map(|route| Net::parse(route).ok_or_else(|| format!("{route} is not a network"))).collect()
    }
}

/// A laptop or a phone that may connect. Its private key is not kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Device {
    /// Also the name in its certificate.
    pub id: String,
    pub gateway_id: String,
    pub name: String,
    /// Its address in the VPN.
    pub address: String,
    pub expires_at: String,
    /// It is to be removed, but the gateway has not confirmed it: it may still get in.
    pub removing: bool,
    pub created_at: String,
}

/// The first address of a range belongs to the gateway.
pub fn first(net: &Net) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(net.network().address) + 1)
}

/// What a person asks for in the wizard.
#[derive(Debug, Clone, Deserialize)]
pub struct WantedGateway {
    pub server_id: String,
    pub endpoint: String,
    pub port: u16,
    /// Empty: the app chooses a free one.
    pub subnet: String,
    pub routes: Vec<String>,
}

/// The same, read and found to be usable by itself. Whether the server agrees is another question.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub endpoint: String,
    pub port: u16,
    pub subnet: Option<Net>,
    pub routes: Vec<Net>,
}

impl WantedGateway {
    pub fn read(&self) -> Result<Plan, String> {
        let endpoint = self.endpoint.trim().to_string();
        // It ends up in the settings of each device.
        if endpoint.is_empty() || !endpoint.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) {
            return Err("Fill in the public address of the server: an IPv4 address or a name.".to_string());
        }
        if self.port == 0 {
            return Err("The port must be between 1 and 65535.".to_string());
        }
        let subnet = match self.subnet.trim() {
            "" => None,
            text => Some(
                Net::parse(text)
                    .filter(|net| net.bits == 24 && net.address.is_private())
                    .ok_or_else(|| format!("{text} cannot be used for the devices. Take a private range that ends in /24, such as 10.8.0.0/24."))?
                    .network(),
            ),
        };
        let mut routes = Vec::new();
        for text in self.routes.iter().map(|text| text.trim()).filter(|text| !text.is_empty()) {
            let route = Net::parse(text)
                .filter(|net| net.address.is_private() && net.network().address.is_private() && net.bits >= 8)
                .ok_or_else(|| format!("{text} is not a private network. Write it like 10.0.0.0/24."))?
                .network();
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
        if let (Some(subnet), true) = (subnet, !routes.is_empty()) {
            if let Some(route) = routes.iter().find(|route| route.overlaps(&subnet)) {
                return Err(format!("{subnet} for the devices overlaps the network {route}. Choose another range for the devices."));
            }
        }
        // The tunnel would then run through itself.
        if let Ok(address) = endpoint.parse::<Ipv4Addr>() {
            if let Some(route) = routes.iter().find(|route| route.contains(&Net { address, bits: 32 })) {
                return Err(format!("Devices connect to {address}, so it cannot also be in the network {route} behind the VPN."));
            }
        }
        Ok(Plan { endpoint, port: self.port, subnet, routes })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/model.rs"]
pub(crate) mod tests;
