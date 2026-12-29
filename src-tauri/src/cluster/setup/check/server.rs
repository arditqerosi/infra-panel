//! What can be said about a server without looking at the others. Each check looks for one thing,
//! and `CHECKS` has the order in which they are shown.

use super::{finding, gb, Facts, GB, MB};
use crate::cluster::setup::network::{Role, CLUSTER_PORTS, PODS, SERVICES};
use crate::net::Net;
use crate::server::security::{Finding, Level};

/// A server that is sold with 2 GB reports a little less.
const CONTROL_MEMORY: u64 = 1750 * MB;
const WORKER_MEMORY: u64 = 450 * MB;
const COMFORTABLE_CONTROL_MEMORY: u64 = 3500 * MB;
const FREE_DISK: u64 = 10 * GB;

struct Server<'a> {
    facts: &'a Facts,
    role: Role,
    user: &'a str,
}

type Check = fn(&Server) -> Option<Finding>;

const CHECKS: &[Check] = &[
    system,
    processor,
    systemd,
    root,
    size,
    disk,
    host_name,
    kubernetes,
    ports,
    networks,
    little_memory,
    web_server,
    docker,
    nftables,
    clock,
];

pub(super) fn judge_server(facts: &Facts, role: Role, user: &str) -> Vec<Finding> {
    let server = Server { facts, role, user };
    CHECKS.iter().filter_map(|check| check(&server)).collect()
}

fn bad(title: &str, detail: impl Into<String>) -> Finding {
    finding(Level::Bad, title, detail, vec![])
}

fn warning(title: &str, detail: impl Into<String>) -> Finding {
    finding(Level::Warning, title, detail, vec![])
}

fn system(server: &Server) -> Option<Finding> {
    let facts = server.facts;
    let system = if facts.system.is_empty() { "an unknown system" } else { &facts.system };
    (!matches!(facts.id.as_str(), "debian" | "ubuntu"))
        .then(|| bad("Not Debian or Ubuntu", format!("The server runs {system}. The app can only install a cluster on Debian and Ubuntu.")))
}

fn processor(server: &Server) -> Option<Finding> {
    let arch = server.facts.arch.as_str();
    (!matches!(arch, "x86_64" | "aarch64")).then(|| bad("The processor is not supported", format!("It is {arch}. k3s needs x86_64 or arm64.")))
}

fn systemd(server: &Server) -> Option<Finding> {
    (!server.facts.systemd).then(|| bad("No systemd", "The cluster runs as a systemd service, and this system does not use systemd."))
}

fn root(server: &Server) -> Option<Finding> {
    let detail = || format!("Installing needs root. The user {} may not use sudo without a password: allow that in /etc/sudoers.d, or let the app sign in as root.", server.user);
    (!server.facts.root).then(|| bad("No root", detail()))
}

fn size(server: &Server) -> Option<Finding> {
    let facts = server.facts;
    let (cores, memory, what, needs) = match server.role {
        Role::Control => (2, CONTROL_MEMORY, "a control server", "2 cores and 2 GB of memory"),
        Role::Worker => (1, WORKER_MEMORY, "a worker", "1 core and 512 MB of memory"),
    };
    let plural = if facts.cores == 1 { "" } else { "s" };
    (facts.cores < cores || facts.memory < memory)
        .then(|| bad("Too small", format!("It has {} core{plural} and {}. As {what} it needs at least {needs}.", facts.cores, gb(facts.memory))))
}

fn disk(server: &Server) -> Option<Finding> {
    let free = server.facts.free_disk;
    (free < FREE_DISK).then(|| bad("Too little free disk space", format!("{} are free. At least 10 GB are needed for the cluster and the images of your apps.", gb(free))))
}

fn host_name(server: &Server) -> Option<Finding> {
    let name = &server.facts.hostname;
    let usable = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'));
    (!usable).then(|| bad("The host name cannot be used", format!("It is \"{name}\". Kubernetes allows only letters, digits, dots and dashes.")))
}

fn kubernetes(server: &Server) -> Option<Finding> {
    let there = &server.facts.kubernetes;
    (!there.is_empty())
        .then(|| finding(Level::Bad, "Kubernetes is already there", "The app does not install over it. If you no longer need it, uninstall it first.", there.clone()))
}

/// A Kubernetes that is there already takes them, and that is told once.
fn ports(server: &Server) -> Option<Finding> {
    let facts = server.facts;
    let taken: Vec<String> = CLUSTER_PORTS.iter().filter(|port| facts.listening.contains(port)).map(|port| format!("TCP {port}")).collect();
    (facts.kubernetes.is_empty() && !taken.is_empty()).then(|| finding(Level::Bad, "Something uses the ports of the cluster", "These ports must be free.", taken))
}

fn networks(server: &Server) -> Option<Finding> {
    let facts = server.facts;
    let inside = |net: &&Net| PODS.contains(net) || SERVICES.contains(net);
    let overlap: Vec<String> = facts.networks.iter().chain(&facts.routes).filter(inside).map(Net::to_string).collect();
    let detail = || format!("k3s uses {PODS} and {SERVICES} for apps. This server already uses a part of them.");
    (facts.kubernetes.is_empty() && !overlap.is_empty()).then(|| finding(Level::Bad, "Its network overlaps the cluster's", detail(), overlap))
}

fn little_memory(server: &Server) -> Option<Finding> {
    let memory = server.facts.memory;
    (server.role == Role::Control && (CONTROL_MEMORY..COMFORTABLE_CONTROL_MEMORY).contains(&memory))
        .then(|| warning("Little memory for a control server", format!("It has {}. It works, but 4 GB leave room for apps.", gb(memory))))
}

fn web_server(server: &Server) -> Option<Finding> {
    let facts = server.facts;
    let web: Vec<String> = [80, 443].iter().filter(|port| facts.listening.contains(port)).map(|port| port.to_string()).collect();
    let detail = || format!("Port {} is in use. The cluster wants ports 80 and 443 for its websites. Stop the web server first, or websites of the cluster do not open through this server.", web.join(" and "));
    (!web.is_empty() && facts.kubernetes.is_empty()).then(|| warning("A web server is running", detail()))
}

fn docker(server: &Server) -> Option<Finding> {
    let containers = match server.facts.containers {
        0 => return None,
        1 => "1 container".to_string(),
        many => format!("{many} containers"),
    };
    Some(warning("Docker runs containers here", format!("{containers} would share the server with the cluster, and Kubernetes does not know what they use.")))
}

fn nftables(server: &Server) -> Option<Finding> {
    (!server.facts.nft)
        .then(|| warning("nftables will be installed", "The app closes the ports of the cluster for everybody else with it. It comes from the system's own packages."))
}

fn clock(server: &Server) -> Option<Finding> {
    (server.facts.synchronised == Some(false)).then(|| {
        warning("The clock is not synchronised", "It can drift, and then the servers stop trusting each other. Turn on time synchronisation: sudo timedatectl set-ntp true")
    })
}
