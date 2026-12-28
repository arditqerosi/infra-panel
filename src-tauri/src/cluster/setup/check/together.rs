//! What only shows when the servers are compared.

use super::{finding, list, Candidate};
use crate::cluster::setup::network::{Addresses, Blocked, Kind, Network, Port};
use crate::server::security::{Finding, Level};

const CLOCKS_APART: f64 = 5.0;
const SLOW_CONTROL: f64 = 10.0;
const FIREWALL_TITLE: &str = "The firewall needs rules for the cluster";

struct Together<'a> {
    servers: &'a [Candidate<'a>],
    addresses: &'a [Addresses],
    network: &'a Network,
}

/// The first part is per server, the second about all of them.
pub(super) fn judge_together(servers: &[Candidate], addresses: &[Addresses], network: &Network) -> (Vec<Vec<Finding>>, Vec<Finding>) {
    let together = Together { servers, addresses, network };
    let mut each: Vec<Vec<Finding>> =
        (0..servers.len()).map(|i| [together.host_name(i), together.firewall(i), together.wireguard(i)].into_iter().flatten().collect()).collect();
    for (to, from) in &network.unreachable {
        each[*to].push(together.unreachable(*to, from));
    }
    for blocked in &network.blocked {
        // The lines for its own firewall solve this first.
        if !each[blocked.to].iter().any(|f| f.title == FIREWALL_TITLE) {
            each[blocked.to].push(together.blocked(blocked));
        }
    }
    (each, [together.clocks(), together.slow()].into_iter().flatten().collect())
}

impl Together<'_> {
    fn names(&self, who: &[usize]) -> String {
        list(&who.iter().map(|i| self.servers[*i].name).collect::<Vec<_>>())
    }

    fn host_name(&self, i: usize) -> Option<Finding> {
        let name = &self.servers[i].facts.hostname;
        let same: Vec<usize> = (0..self.servers.len()).filter(|j| *j != i && self.servers[*j].facts.hostname == *name).collect();
        let detail = || format!("It is called \"{name}\", like {}. Kubernetes tells servers apart by their host name: sudo hostnamectl set-hostname <name>", self.names(&same));
        (!same.is_empty()).then(|| finding(Level::Bad, "The host name is not unique", detail(), vec![]))
    }

    fn firewall(&self, i: usize) -> Option<Finding> {
        let firewall = self.servers[i].facts.firewall.as_ref()?;
        let others: Vec<_> = self.addresses.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, a)| a.of(self.network.kind)).collect();
        let missing = firewall.missing(&others);
        let detail = || format!("{} is on and would keep the servers and apps of the cluster apart. Run these lines on this server, then check again.", firewall.name());
        (!missing.is_empty()).then(|| finding(Level::Bad, FIREWALL_TITLE, detail(), missing))
    }

    fn wireguard(&self, i: usize) -> Option<Finding> {
        let detail = "Without a private network the cluster needs it. Most systems have it in their kernel, but it could not be confirmed here.";
        (self.network.kind == Kind::Public && !self.servers[i].facts.wireguard).then(|| finding(Level::Warning, "WireGuard was not found", detail, vec![]))
    }

    fn unreachable(&self, to: usize, from: &[usize]) -> Finding {
        let detail = match self.addresses[to].of(self.network.kind) {
            Some(address) => format!("{} got no answer from {address}. Look at the network and the firewall at your provider.", self.names(from)),
            None => "It has no address that the others could use.".to_string(),
        };
        finding(Level::Bad, "The other servers do not reach it", detail, vec![])
    }

    fn blocked(&self, blocked: &Blocked) -> Finding {
        let (udp, tcp): (Vec<_>, Vec<_>) = blocked.ports.iter().partition(|(port, _)| matches!(port, Port::Udp(_)));
        let lines: Vec<String> = tcp.iter().chain(&udp).map(|(port, from)| format!("{port}, from {}", self.names(from))).collect();
        let whose = if self.network.kind == Kind::Private { "for the private addresses of the other servers" } else { "for the addresses of the other servers" };
        if tcp.is_empty() {
            // No answer over UDP proves nothing.
            let detail = format!("Apps on different servers talk through it. It is closed, or the answer was kept back. Make sure that it is open {whose}.");
            return finding(Level::Warning, "A port could not be confirmed", detail, lines);
        }
        let detail = format!("Something drops them, most likely the firewall at your provider. Open them there {whose} only, never for everybody.");
        finding(Level::Bad, "Ports between the servers are closed", detail, lines)
    }

    fn clocks(&self) -> Option<Finding> {
        let clocks = self.servers.iter().map(|s| s.facts.ahead);
        let apart = clocks.clone().fold(f64::MIN, f64::max) - clocks.fold(f64::MAX, f64::min);
        (apart > CLOCKS_APART).then(|| finding(Level::Bad, "The clocks differ", format!("They are up to {apart:.0} seconds apart. On each server: sudo timedatectl set-ntp true"), vec![]))
    }

    fn slow(&self) -> Option<Finding> {
        let slowest = self.network.slowest_control.filter(|ms| *ms > SLOW_CONTROL)?;
        let detail = format!("An answer takes up to {slowest:.0} ms. They agree on every change, so more than 10 ms makes the cluster slow or unstable.");
        Some(finding(Level::Warning, "The control servers are far apart", detail, vec![]))
    }
}
