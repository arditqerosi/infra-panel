//! `ufw` and `firewalld` drop what the servers and pods of a cluster send each other, unless they
//! are told not to. The app shows the missing lines; it does not change these firewalls.

use crate::cluster::setup::network::{PODS, SERVICES};
use crate::net::Net;
use std::net::Ipv4Addr;

#[derive(Debug, Clone, PartialEq)]
pub enum Firewall {
    /// The answer of `ufw status`.
    Ufw(String),
    /// The sources of the zone `trusted`.
    Firewalld(String),
}

impl Firewall {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Ufw(_) => "ufw",
            Self::Firewalld(_) => "firewalld",
        }
    }

    /// The commands that are still needed, for a server with these other nodes.
    pub fn missing(&self, others: &[Ipv4Addr]) -> Vec<String> {
        let one = |address: &Ipv4Addr| Net { address: *address, bits: 32 };
        let sources = others.iter().map(one).chain([PODS, SERVICES]);
        let short = |net: Net| if net.bits == 32 { net.address.to_string() } else { net.to_string() };
        match self {
            Self::Ufw(status) => {
                let rules: Vec<Rule> = status.lines().filter_map(Rule::parse).collect();
                let allowed = |forward: bool, to: Option<Net>, from: Option<Net>| {
                    rules.iter().any(|rule| rule.forward == forward && covers(rule.to, to) && covers(rule.from, from))
                };
                let mut lines: Vec<String> =
                    sources.filter(|net| !allowed(false, None, Some(*net))).map(|net| format!("sudo ufw allow from {}", short(net))).collect();
                if !allowed(true, None, Some(PODS)) {
                    lines.push(format!("sudo ufw route allow from {PODS}"));
                }
                if !allowed(true, Some(PODS), None) {
                    lines.push(format!("sudo ufw route allow to {PODS}"));
                }
                lines
            }
            Self::Firewalld(trusted) => {
                let trusted: Vec<Net> = trusted.split_whitespace().filter_map(Net::parse).collect();
                let mut lines: Vec<String> = sources
                    .filter(|net| !trusted.iter().any(|t| t.contains(net)))
                    .map(|net| format!("sudo firewall-cmd --permanent --zone=trusted --add-source={}", short(net)))
                    .collect();
                if !lines.is_empty() {
                    lines.push("sudo firewall-cmd --reload".to_string());
                }
                lines
            }
        }
    }
}

/// One line of `ufw status` that allows something on every port. None stands for "Anywhere".
struct Rule {
    to: Option<Net>,
    from: Option<Net>,
    forward: bool,
}

impl Rule {
    fn parse(line: &str) -> Option<Self> {
        let (to, rest) = line.split_once(" ALLOW")?;
        let rest = rest.split('#').next().unwrap_or_default().trim();
        let (forward, from) = match rest.split_once(' ') {
            Some(("FWD", from)) => (true, from),
            Some(("OUT", _)) => return None,
            Some(("IN", from)) => (false, from),
            _ => (false, rest),
        };
        let side = |text: &str| match text.trim() {
            "Anywhere" => Some(None),
            // "22/tcp" and "10.0.0.5 22/tcp" allow one port only.
            other => Net::parse(other).map(Some),
        };
        Some(Self { to: side(to)?, from: side(from)?, forward })
    }
}

fn covers(rule: Option<Net>, wanted: Option<Net>) -> bool {
    match (rule, wanted) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(rule), Some(wanted)) => rule.contains(&wanted),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/firewall.rs"]
mod tests;
