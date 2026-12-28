//! Which addresses the servers of a new cluster use for each other, and whether they get through.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::Ipv4Addr;

/// The networks k3s gives to pods and to services.
pub const PODS: Net = Net { address: Ipv4Addr::new(10, 42, 0, 0), bits: 16 };
pub const SERVICES: Net = Net { address: Ipv4Addr::new(10, 43, 0, 0), bits: 16 };

const API: u16 = 6443;
const ETCD: [u16; 2] = [2379, 2380];
const KUBELET: u16 = 10250;
/// Must be free on every server.
pub const CLUSTER_PORTS: [u16; 4] = [API, ETCD[0], ETCD[1], KUBELET];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Role {
    Control,
    Worker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    pub address: Ipv4Addr,
    pub bits: u8,
}

impl Net {
    /// `10.0.0.3/24`; without a length it is one address.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, bits) = text.split_once('/').unwrap_or((text, "32"));
        Some(Self { address: address.parse().ok()?, bits: bits.parse().ok().filter(|bits| *bits <= 32)? })
    }

    fn start(&self, bits: u8) -> u32 {
        u32::from(self.address).checked_shr(32 - u32::from(bits)).unwrap_or(0)
    }

    /// `other` lies in this network, or is the same one.
    pub fn contains(&self, other: &Net) -> bool {
        self.bits <= other.bits && self.start(self.bits) == other.start(self.bits)
    }
}

impl std::fmt::Display for Net {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.address, self.bits)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, sqlx::Type, Deserialize)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Kind {
    Private,
    /// Over the internet: k3s encrypts what the pods send with WireGuard.
    Public,
}

impl Kind {
    /// The port over which pods on different servers talk.
    pub fn pod_port(self) -> u16 {
        match self {
            Kind::Private => 8472,
            Kind::Public => 51820,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Port {
    Tcp(u16),
    Udp(u16),
}

impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Port::Tcp(port) => write!(f, "TCP {port}"),
            Port::Udp(port) => write!(f, "UDP {port}"),
        }
    }
}

/// What one server found out about one address of another.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub milliseconds: Option<f64>,
    /// The ports that answered. "Refused" is an answer: nothing listens there yet, but nothing is in the way.
    pub answered: HashSet<Port>,
}

/// By the server that asked and the address it asked.
pub type Probes = HashMap<(usize, Ipv4Addr), Probe>;

/// The addresses a server could be reached at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Addresses {
    pub private: Option<Ipv4Addr>,
    pub public: Option<Ipv4Addr>,
}

impl Addresses {
    pub fn of(&self, kind: Kind) -> Option<Ipv4Addr> {
        match kind {
            Kind::Private => self.private,
            Kind::Public => self.public,
        }
    }

    pub fn settle(&mut self, kind: Kind, address: Option<Ipv4Addr>) {
        match kind {
            Kind::Private => self.private = address,
            Kind::Public => self.public = address,
        }
    }

    pub fn all(&self) -> impl Iterator<Item = Ipv4Addr> {
        self.private.into_iter().chain(self.public)
    }
}

/// For each server the private address in the network that most of the others are in too.
pub fn addresses(servers: &[Vec<Net>]) -> Vec<Addresses> {
    let private = |net: &&Net| net.address.is_private();
    servers
        .iter()
        .enumerate()
        .map(|(me, own)| {
            let shared = |net: &Net| {
                servers.iter().enumerate().filter(|(i, nets)| *i != me && nets.iter().any(|n| net.contains(&Net { bits: 32, ..*n }))).count()
            };
            // `max_by_key` takes the last of equals, and the first address is the main one.
            Addresses {
                private: own.iter().filter(private).rev().max_by_key(|net| shared(net)).map(|net| net.address),
                public: own.iter().find(|net| !net.address.is_private()).map(|net| net.address),
            }
        })
        .collect()
}

/// The shell command with which a server tries the addresses of the others. It opens no port anywhere.
pub fn probe_command(targets: &[(Ipv4Addr, u16)]) -> String {
    let mut script = String::from(
        r#"export LC_ALL=C
tcp() { out=$(timeout 3 bash -c "exec 3<>/dev/tcp/$1/$2" 2>&1); code=$?
  case "$code:$out" in 0:*|*refused*) echo "tcp $1 $2";; esac; }
udp() { for i in 1 2 3; do
  out=$(timeout 3 bash -c "exec 3<>/dev/udp/$1/$2; printf x >&3; sleep 0.4; printf x >&3" 2>&1)
  case "$out" in *refused*) echo "udp $1 $2"; return;; esac; sleep 1; done; }
"#,
    );
    for (address, ssh) in targets {
        script.push_str(&format!("(ping -c 3 -i 0.2 -W 2 {address} 2>/dev/null | sed -n 's|^rtt[^=]*= [^/]*/\\([0-9.]*\\)/.*|ping {address} \\1|p') &\n"));
        for port in std::iter::once(*ssh).chain(CLUSTER_PORTS) {
            script.push_str(&format!("tcp {address} {port} &\n"));
        }
        for kind in [Kind::Private, Kind::Public] {
            script.push_str(&format!("udp {address} {} &\n", kind.pod_port()));
        }
    }
    script.push_str("wait");
    format!("bash -c {}", crate::ssh::shell_quote(&script))
}

pub fn read_probes(from: usize, text: &str, probes: &mut Probes) {
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [what, address, value] = words[..] else { continue };
        let Ok(address) = address.parse() else { continue };
        let probe = probes.entry((from, address)).or_default();
        match what {
            "ping" => probe.milliseconds = value.parse().ok(),
            "tcp" => probe.answered.extend(value.parse().ok().map(Port::Tcp)),
            "udp" => probe.answered.extend(value.parse().ok().map(Port::Udp)),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Blocked {
    pub to: usize,
    /// Per port the servers that got no answer.
    pub ports: BTreeMap<Port, Vec<usize>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub kind: Kind,
    /// Servers that some of the others do not reach at all, with those others.
    pub unreachable: Vec<(usize, Vec<usize>)>,
    pub blocked: Vec<Blocked>,
    /// The slowest answer between two servers, and between two control servers.
    pub slowest: Option<f64>,
    pub slowest_control: Option<f64>,
}

/// The private network when all servers reach each other in it, otherwise the public addresses.
pub fn judge(roles: &[Role], addresses: &[Addresses], probes: &Probes) -> Network {
    let private = judge_kind(Kind::Private, roles, addresses, probes);
    if private.unreachable.is_empty() {
        return private;
    }
    let public = judge_kind(Kind::Public, roles, addresses, probes);
    let missing = |network: &Network| network.unreachable.iter().map(|(_, from)| from.len()).sum::<usize>();
    if missing(&public) < missing(&private) { public } else { private }
}

pub fn judge_kind(kind: Kind, roles: &[Role], addresses: &[Addresses], probes: &Probes) -> Network {
    let mut network = Network { kind, unreachable: Vec::new(), blocked: Vec::new(), slowest: None, slowest_control: None };
    let slower = |old: &mut Option<f64>, new: Option<f64>| *old = (*old).into_iter().chain(new).reduce(f64::max);
    for (to, its) in addresses.iter().enumerate() {
        let others = (0..addresses.len()).filter(|from| *from != to);
        // An address that two servers have leads to one of them only.
        let address = its.of(kind).filter(|address| addresses.iter().filter(|a| a.of(kind) == Some(*address)).count() == 1);
        let (mut without, mut ports) = (Vec::new(), BTreeMap::<Port, Vec<usize>>::new());
        for from in others {
            let probe = address.and_then(|address| probes.get(&(from, address))).filter(|p| p.milliseconds.is_some() || !p.answered.is_empty());
            let Some(probe) = probe else {
                without.push(from);
                continue;
            };
            for port in needed(roles[from], roles[to], kind) {
                if !probe.answered.contains(&port) {
                    ports.entry(port).or_default().push(from);
                }
            }
            slower(&mut network.slowest, probe.milliseconds);
            if roles[from] == Role::Control && roles[to] == Role::Control {
                slower(&mut network.slowest_control, probe.milliseconds);
            }
        }
        if !without.is_empty() {
            network.unreachable.push((to, without));
        }
        if !ports.is_empty() {
            network.blocked.push(Blocked { to, ports });
        }
    }
    network
}

fn needed(from: Role, to: Role, kind: Kind) -> Vec<Port> {
    let mut ports = vec![Port::Tcp(KUBELET), Port::Udp(kind.pod_port())];
    if to == Role::Control {
        ports.push(Port::Tcp(API));
        if from == Role::Control {
            ports.extend(ETCD.map(Port::Tcp));
        }
    }
    ports
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/network.rs"]
mod tests;
