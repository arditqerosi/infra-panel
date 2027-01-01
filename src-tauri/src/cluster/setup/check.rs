//! Looks at the servers a new cluster is made of. It only reads: nothing is installed, started or
//! changed on them.

mod server;
mod together;

use server::judge_server;
use together::judge_together;

use crate::cluster::setup::config::K3S_VERSION;
use crate::cluster::setup::firewall::Firewall;
use crate::cluster::setup::repository::ClusterSetup;
use crate::cluster::setup::network::{self, Kind, Role};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::net::Net;
use crate::server::model::Server;
use crate::server::security::{Finding, Level, AS_ROOT};
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tauri::State;

const ANSWER_WITHIN: Duration = Duration::from_secs(45);
const GB: u64 = 1024 * 1024 * 1024;
const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct ChosenServer {
    pub server_id: String,
    pub role: Role,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckedServer {
    pub server_id: String,
    pub name: String,
    pub role: Role,
    pub system: Option<String>,
    pub cores: Option<u32>,
    pub memory: Option<u64>,
    pub free_disk: Option<u64>,
    /// Where the other servers reach it.
    pub address: Option<String>,
    /// `Bad` stops the installation.
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClusterCheck {
    pub servers: Vec<CheckedServer>,
    pub network: Option<Kind>,
    pub slowest_ms: Option<f64>,
    /// About all of them together.
    pub findings: Vec<Finding>,
    pub ready: bool,
}

/// What a server says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
struct Facts {
    id: String,
    system: String,
    arch: String,
    systemd: bool,
    root: bool,
    cores: u32,
    memory: u64,
    free_disk: u64,
    hostname: String,
    /// What of Kubernetes is there already.
    kubernetes: Vec<String>,
    /// Such as `v1.36.8+k3s1`, empty without k3s.
    k3s: String,
    containers: u32,
    listening: Vec<u16>,
    synchronised: Option<bool>,
    nft: bool,
    wireguard: bool,
    networks: Vec<Net>,
    routes: Vec<Net>,
    firewall: Option<Firewall>,
    /// Seconds this server's clock is ahead of this computer's.
    ahead: f64,
}

fn facts_command() -> String {
    let script = format!(
        r#"{AS_ROOT}
export LC_ALL=C
( . /etc/os-release 2>/dev/null; echo "id=$ID"; echo "system=$PRETTY_NAME" )
echo "arch=$(uname -m)"
[ -d /run/systemd/system ] && echo systemd=yes
root true && echo root=yes
echo "cores=$(nproc 2>/dev/null)"
echo "memory=$(sed -n 's/^MemTotal: *\([0-9]*\) kB/\1/p' /proc/meminfo)"
for d in /var/lib/rancher /var/lib /; do [ -d "$d" ] && break; done
echo "disk=$(df -Pk "$d" | awk 'NR==2 {{print $4}}')"
echo "hostname=$(hostname)"
for p in k3s kubelet kubeadm microk8s rke2 k0s; do command -v $p >/dev/null 2>&1 && echo "kubernetes=$p"; done
for f in /etc/rancher/k3s /var/lib/rancher /etc/kubernetes /var/lib/kubelet /var/lib/etcd; do [ -e $f ] && echo "kubernetes=$f"; done
[ -x /usr/local/bin/k3s ] && echo "k3s=$(/usr/local/bin/k3s --version 2>/dev/null | awk 'NR==1 {{print $3}}')"
command -v docker >/dev/null 2>&1 && echo "containers=$({{ docker ps -q 2>/dev/null || root docker ps -q 2>/dev/null; }} | wc -l)"
ss -Hltn 2>/dev/null | awk '{{n=split($4,a,":"); print "port=" a[n]}}' | sort -u
command -v timedatectl >/dev/null 2>&1 && echo "synchronised=$(timedatectl show -p NTPSynchronized --value 2>/dev/null)"
command -v nft >/dev/null 2>&1 && echo nft=yes
{{ [ -d /sys/module/wireguard ] || modprobe -n -q wireguard 2>/dev/null; }} && echo wireguard=yes
ip -4 -o addr show scope global 2>/dev/null | awk '{{print "address=" $2 " " $4}}'
ip -4 route show 2>/dev/null | awk '$1 != "default" {{print "route=" $1 " " $0}}'
if command -v ufw >/dev/null 2>&1; then root ufw status 2>/dev/null | sed 's/^/ufw=/'; fi
if command -v firewall-cmd >/dev/null 2>&1 && root firewall-cmd --state >/dev/null 2>&1; then echo "firewalld=$(root firewall-cmd --zone=trusted --list-sources 2>/dev/null)"; fi
exit 0"#
    );
    format!("sh -c {}", shell_quote(&script))
}

/// Networks between containers, and tunnels: the other servers are not there.
fn is_inner(interface: &str) -> bool {
    ["docker", "br-", "veth", "cni", "flannel", "virbr", "tailscale", "wg", "tun", "tap", "lo"].iter().any(|name| interface.starts_with(name))
}

fn read_facts(text: &str) -> Facts {
    let mut facts = Facts::default();
    let (mut ufw, mut firewalld) = (Vec::new(), None);
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        let value = value.trim();
        match key {
            "id" => facts.id = value.to_string(),
            "system" => facts.system = value.to_string(),
            "arch" => facts.arch = value.to_string(),
            "systemd" => facts.systemd = true,
            "root" => facts.root = true,
            "cores" => facts.cores = value.parse().unwrap_or(0),
            "memory" => facts.memory = value.parse::<u64>().unwrap_or(0) * 1024,
            "disk" => facts.free_disk = value.parse::<u64>().unwrap_or(0) * 1024,
            "hostname" => facts.hostname = value.to_lowercase(),
            "kubernetes" => facts.kubernetes.push(value.to_string()),
            "k3s" => facts.k3s = value.to_string(),
            "containers" => facts.containers = value.parse().unwrap_or(0),
            "port" => facts.listening.extend(value.parse::<u16>()),
            "synchronised" => facts.synchronised = Some(value == "yes"),
            "nft" => facts.nft = true,
            "wireguard" => facts.wireguard = true,
            "address" => {
                if let Some((interface, net)) = value.split_once(' ') {
                    if !is_inner(interface) {
                        facts.networks.extend(Net::parse(net));
                    }
                }
            }
            "route" => facts.routes.extend(value.split(' ').next().and_then(Net::parse)),
            "ufw" => ufw.push(value),
            "firewalld" => firewalld = Some(value.to_string()),
            _ => {}
        }
    }
    let ufw_on = ufw.first().is_some_and(|status| *status == "Status: active");
    facts.firewall = if ufw_on { Some(Firewall::Ufw(ufw.join("\n"))) } else { firewalld.map(Firewall::Firewalld) };
    facts
}

fn finding(level: Level, title: &str, detail: impl Into<String>, items: Vec<String>) -> Finding {
    Finding { level, title: title.to_string(), detail: detail.into(), items }
}

/// `v1.36.8+k3s1` is (1, 36).
fn minor_version(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.strip_prefix('v')?.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// A new server gets the k3s this app brings. Kubernetes does not support one that is newer than
/// the control servers.
fn judge_member(facts: &Facts) -> Vec<Finding> {
    if facts.k3s.is_empty() || minor_version(&facts.k3s) >= minor_version(K3S_VERSION) {
        return Vec::new();
    }
    let detail = format!("It runs {}, and a new server would get {K3S_VERSION}. Update k3s on the servers of this cluster first, then check again.", facts.k3s);
    vec![finding(Level::Bad, "Its k3s is too old to add servers", detail, vec![])]
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GB as f64)
}

fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

struct Candidate<'a> {
    name: &'a str,
    role: Role,
    facts: Facts,
}

/// etcd needs a majority, so an even number protects no better than one less.
fn check_choice(chosen: &[ChosenServer]) -> Result<(), String> {
    let control = chosen.iter().filter(|c| c.role == Role::Control).count();
    if !matches!(control, 1 | 3 | 5) {
        return Err(format!("A cluster needs 1, 3 or 5 control servers, not {control}."));
    }
    let mut ids: Vec<&str> = chosen.iter().map(|c| c.server_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != chosen.len() {
        return Err("A server was chosen twice.".to_string());
    }
    Ok(())
}

async fn ask(session: &SshSession, command: &str) -> Result<String, String> {
    match tokio::time::timeout(ANSWER_WITHIN, session.execute_full(command)).await {
        Ok(output) => Ok(output.map_err(|e| e.to_string())?.stdout),
        Err(_) => Err("The server did not finish the check in time.".to_string()),
    }
}

async fn look(server: &Server) -> Result<(SshSession, Facts), String> {
    let session = service::ssh_session_long_lived(server).await?;
    let now = || chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let before = now();
    let clock = ask(&session, "date +%s").await?;
    let here = (before + now()) / 2.0;
    let mut facts = read_facts(&ask(&session, &facts_command()).await?);
    // `date` cuts off the part of the second.
    facts.ahead = clock.trim().parse::<f64>().map(|there| there + 0.5 - here).unwrap_or(0.0);
    Ok((session, facts))
}

pub async fn check(chosen: Vec<(Server, Role)>) -> ClusterCheck {
    check_with(chosen, None).await
}

/// `cluster`: the finished cluster that some of the chosen servers are a part of already.
async fn check_with(chosen: Vec<(Server, Role)>, cluster: Option<&ClusterSetup>) -> ClusterCheck {
    let member = |id: &str| cluster.and_then(|c| c.nodes.iter().find(|n| n.server_id == id));
    let looked = join_all(chosen.iter().map(|(server, _)| look(server))).await;
    let mut result: Vec<CheckedServer> = Vec::new();
    let (mut sessions, mut candidates, mut places) = (Vec::new(), Vec::new(), Vec::new());
    for (place, ((server, role), looked)) in chosen.iter().zip(looked).enumerate() {
        let mut checked = CheckedServer {
            server_id: server.id.clone(),
            name: server.name.clone(),
            role: *role,
            system: None,
            cores: None,
            memory: None,
            free_disk: None,
            address: None,
            findings: Vec::new(),
        };
        match looked {
            Err(error) => checked.findings.push(finding(Level::Bad, "The app cannot look at it", error, vec![])),
            Ok((session, facts)) => {
                checked.findings = if member(&server.id).is_none() { judge_server(&facts, *role, &server.username) } else { judge_member(&facts) };
                checked.system = Some(facts.system.clone());
                checked.cores = Some(facts.cores);
                checked.memory = Some(facts.memory);
                checked.free_disk = Some(facts.free_disk);
                sessions.push(session);
                candidates.push(Candidate { name: &server.name, role: *role, facts });
                places.push(place);
            }
        }
        result.push(checked);
    }

    let (mut kind, mut slowest_ms, mut findings) = (None, None, Vec::new());
    if candidates.len() > 1 {
        let mut addresses = network::addresses(&candidates.iter().map(|c| c.facts.networks.clone()).collect::<Vec<_>>());
        for (its, place) in addresses.iter_mut().zip(&places) {
            // The cluster has settled on these.
            if let (Some(cluster), Some(node)) = (cluster, member(&chosen[*place].0.id)) {
                its.settle(cluster.network, node.address.parse().ok());
            }
        }
        let targets = |me: usize| {
            let others = addresses.iter().zip(&places).enumerate().filter(move |(i, _)| *i != me);
            others.flat_map(|(_, (its, place))| its.all().map(|a| (a, chosen[*place].0.port as u16))).collect::<Vec<_>>()
        };
        let answers = join_all(sessions.iter().enumerate().map(|(me, session)| {
            let command = network::probe_command(&targets(me));
            async move { ask(session, &command).await }
        }))
        .await;
        let mut probes = HashMap::new();
        for (me, answer) in answers.iter().enumerate() {
            match answer {
                Ok(text) => network::read_probes(me, text, &mut probes),
                Err(error) => result[places[me]].findings.push(finding(Level::Bad, "It could not test the network", error.clone(), vec![])),
            }
        }
        let roles: Vec<Role> = candidates.iter().map(|c| c.role).collect();
        let mut network = match cluster {
            Some(cluster) => network::judge_kind(cluster.network, &roles, &addresses, &probes),
            None => network::judge(&roles, &addresses, &probes),
        };
        // Their own firewall still keeps the new ones out. It is opened before those join.
        network.blocked.retain(|blocked| member(&chosen[places[blocked.to]].0.id).is_none());
        let (each, all) = judge_together(&candidates, &addresses, &network);
        for ((place, more), its) in places.iter().zip(each).zip(&addresses) {
            result[*place].findings.extend(more);
            result[*place].address = its.of(network.kind).map(|a| a.to_string());
        }
        (kind, slowest_ms, findings) = (Some(network.kind), network.slowest, all);
    } else if let (Some(candidate), Some(place)) = (candidates.first(), places.first()) {
        let own = network::addresses(std::slice::from_ref(&candidate.facts.networks));
        result[*place].address = own[0].all().next().map(|a| a.to_string());
        if let Some(missing) = candidate.facts.firewall.as_ref().map(|f| f.missing(&[])).filter(|m| !m.is_empty()) {
            result[*place].findings.push(finding(Level::Bad, "The firewall needs rules for the cluster", "It would keep the apps of the cluster apart. Run these lines on this server, then check again.", missing));
        }
    }

    for server in &mut result {
        server.findings.sort_by_key(|f| f.level);
    }
    let stops = |findings: &[Finding]| findings.iter().any(|f| f.level == Level::Bad);
    let ready = !stops(&findings) && !result.iter().any(|s| stops(&s.findings));
    ClusterCheck { servers: result, network: kind, slowest_ms, findings, ready }
}

pub async fn check_chosen(pool: &DbPool, chosen: &[ChosenServer]) -> Result<ClusterCheck, String> {
    check_choice(chosen)?;
    let mut servers = Vec::new();
    for choice in chosen {
        servers.push((service::find(pool, &choice.server_id).await?, choice.role));
    }
    Ok(check(servers).await)
}

/// The cluster as it would be with these servers too. `chosen`: only the new ones.
pub async fn check_addition(pool: &DbPool, cluster: &ClusterSetup, chosen: &[ChosenServer]) -> Result<ClusterCheck, String> {
    let members: Vec<ChosenServer> = cluster.nodes.iter().map(|n| ChosenServer { server_id: n.server_id.clone(), role: n.role }).collect();
    if chosen.is_empty() {
        return Err("Choose a server to add.".to_string());
    }
    if let Some(twice) = cluster.nodes.iter().find(|n| chosen.iter().any(|c| c.server_id == n.server_id)) {
        return Err(format!("{} already belongs to this cluster.", twice.name));
    }
    let all: Vec<ChosenServer> = members.iter().chain(chosen).cloned().collect();
    // Workers never change how many control servers may die.
    if chosen.iter().any(|c| c.role == Role::Control) {
        check_choice(&all)?;
    }
    let mut servers = Vec::new();
    for choice in &all {
        servers.push((service::find(pool, &choice.server_id).await?, choice.role));
    }
    Ok(check_with(servers, Some(cluster)).await)
}

#[tauri::command]
pub async fn check_cluster_servers(pool: State<'_, DbPool>, chosen: Vec<ChosenServer>) -> CmdResult<ClusterCheck> {
    check_chosen(pool.inner(), &chosen).await
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/check.rs"]
mod tests;
