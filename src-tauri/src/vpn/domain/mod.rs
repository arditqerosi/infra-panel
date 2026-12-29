//! Domains that only the VPN may open. The app looks, shows what has to change,
//! and tests. It writes a rule or DNS records only after the person has seen the change. Only a test makes a domain "VPN only".

pub mod cluster;
pub mod commands;
pub mod dns;
pub mod lines;
pub mod look;
pub mod nginx;
pub mod repository;
pub mod rule;
pub mod test;
pub mod watch;

use crate::vpn::model::Gateway;
use crate::vpn::probe::{Finding, Verdict};
use serde::Serialize;
use std::net::IpAddr;

impl Domain {
    /// Where the name has to lead.
    pub fn target(&self, gateway: &Gateway) -> Result<std::net::Ipv4Addr, String> {
        match &self.in_cluster {
            Some(place) => Ok(place.way.target),
            None => gateway.address(),
        }
    }

    pub fn asked_paths(&self) -> Vec<String> {
        self.paths.iter().chain(self.found_paths.iter().filter(|path| !self.paths.contains(path))).cloned().collect()
    }
}

/// The Ingress that serves a domain, and the way to it through the VPN.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct InCluster {
    pub cluster_id: String,
    pub namespace: String,
    pub ingress: String,
    #[serde(flatten)]
    pub way: cluster::Way,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Domain {
    pub id: String,
    pub gateway_id: String,
    /// The project that serves it, when it is one of the app's.
    pub project_id: Option<String>,
    pub domain: String,
    /// `None`: the server of the gateway serves it.
    pub in_cluster: Option<InCluster>,
    /// Tested besides `/`: a proxy can answer a single path without asking the rule.
    pub paths: Vec<String>,
    /// The same, but found in the Ingresses of the cluster.
    pub found_paths: Vec<String>,
    /// Published ports that would lead past the proxy.
    pub ports: Vec<u16>,
    /// Open ports of which the app does not know whether they lead to the domain.
    pub unsure: Vec<u16>,
    /// Those of which the person said that they do not.
    pub fine_ports: Vec<u16>,
    /// Public addresses of the server. They serve the domain also without a DNS record.
    pub addresses: Vec<String>,
    /// The server was looked at once, so ports and addresses are known.
    pub looked: bool,
    /// `None` = never tested.
    pub state: Option<Verdict>,
    /// It was "VPN only" once. Until then the rule is still on its way.
    pub was_private: bool,
    /// Why the last test through the VPN proved nothing. Until one does, a refusal outside is no proof.
    pub doubt: Option<String>,
    /// The person was told that it is public again.
    pub told: bool,
    pub why: Option<String>,
    pub result: Option<Tested>,
    pub tested_at: Option<String>,
    /// The DNS records before the app changed them.
    pub dns_before: Option<dns::Before>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Tested {
    pub finding: Finding,
    /// The rule is live at every address of the server, so DNS may change.
    #[serde(default)]
    pub rule_is_live: bool,
    /// What was asked through the VPN was refused there too, or did not answer.
    #[serde(default)]
    pub doubt: Option<String>,
    /// Where the name leads now, as this computer sees it.
    pub leads_to: Vec<String>,
    /// It leads into the VPN, so devices need no more than its name.
    pub leads_to_vpn: bool,
}

/// Not one of a home, office or provider network, nor of this machine.
pub fn is_public(address: &IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let shared = v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]);
            !(shared || v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified())
        }
        IpAddr::V6(v6) => !(v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80),
    }
}

/// A name with at least one dot, as it can stand in a certificate. It ends up in commands and in
/// settings that a person copies.
pub fn read_domain(text: &str) -> Result<String, String> {
    let name = text.trim().trim_end_matches('.').to_ascii_lowercase();
    let label = |label: &str| !label.is_empty() && label.len() < 64 && !label.starts_with('-') && !label.ends_with('-') && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let fine = name.len() < 254 && name.contains('.') && name.split('.').all(label) && name.parse::<IpAddr>().is_err();
    if fine { Ok(name) } else { Err(format!("“{}” is not a domain. Write it like staging.example.com.", text.trim())) }
}

pub fn read_paths(paths: &[String]) -> Result<Vec<String>, String> {
    let mut read: Vec<String> = Vec::new();
    for path in paths.iter().map(|path| path.trim()).filter(|path| !path.is_empty() && *path != "/") {
        if !path.starts_with('/') || path.len() > 300 || path.chars().any(|c| c.is_whitespace() || c.is_control() || c == '#') {
            return Err(format!("“{path}” is not a path. Write it like /health."));
        }
        if !read.iter().any(|known| known == path) {
            read.push(path.to_string());
        }
    }
    if read.len() > 20 { Err("At most 20 paths can be tested".to_string()) } else { Ok(read) }
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/mod.rs"]
pub mod tests;
