//! Looks whether a server can be a gateway. It only reads.

use crate::cluster::setup::network::{PODS, SERVICES};
use crate::error::map_err;
use crate::net::Net;
use crate::server::model::Server;
use crate::server::security::{Finding, Level, AS_ROOT};
use crate::ssh::{shell_quote, SshSession};
use crate::vpn::model::{first, Plan};
use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

const ANSWER_WITHIN: Duration = Duration::from_secs(45);

/// A file that the installation writes, for the person to read first. None of them is secret.
#[derive(Debug, Clone, Serialize)]
pub struct ShownFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GatewayCheck {
    /// The one that was asked for, or a free one.
    pub subnet: Option<String>,
    /// `Bad` stops the installation.
    pub findings: Vec<Finding>,
    pub ready: bool,
    pub files: Vec<ShownFile>,
}

/// What a server says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
struct Facts {
    id: String,
    system: String,
    systemd: bool,
    root: bool,
    tunnel: bool,
    /// Settings of an OpenVPN, or a gateway that this app made earlier.
    others: Vec<String>,
    udp: Vec<u16>,
    addresses: Vec<Net>,
    routes: Vec<Net>,
    firewall: Option<String>,
    /// Rules of its own that close everything they do not name.
    closed: bool,
}

fn facts_command() -> String {
    let script = format!(
        r#"{AS_ROOT}
export LC_ALL=C
( . /etc/os-release 2>/dev/null; echo "id=$ID"; echo "system=$PRETTY_NAME" )
[ -d /run/systemd/system ] && echo systemd=yes
root true && echo root=yes
{{ [ -c /dev/net/tun ] || root modprobe -n -q tun; }} 2>/dev/null && echo tunnel=yes
root sh -c 'for f in /etc/openvpn/*.conf /etc/openvpn/server/*.conf /etc/openvpn/client/*.conf /var/lib/deployment-app/vpn/owner; do [ ! -e "$f" ] || echo "other=$f"; done' 2>/dev/null
ss -Hlun 2>/dev/null | awk '{{n=split($4,a,":"); print "udp=" a[n]}}' | sort -u
ip -4 -o addr show 2>/dev/null | awk '$2 != "lo" {{print "address=" $4}}'
ip -4 route show table all 2>/dev/null | awk '$1 != "default" && $1 !~ /^(local|broadcast|unreachable|multicast)$/ {{print "route=" $1}}' | sort -u
if command -v ufw >/dev/null 2>&1 && root ufw status 2>/dev/null | grep -q '^Status: active'; then echo firewall=ufw
elif command -v firewall-cmd >/dev/null 2>&1 && root firewall-cmd --state >/dev/null 2>&1; then echo firewall=firewalld
elif root nft list ruleset 2>/dev/null | awk '/^[ \t]*chain /{{on=0}} /hook input/{{on=1; if (/policy drop/) shut=1}} on && /^[ \t]*(counter packets [0-9]+ bytes [0-9]+ )?(drop|reject)/{{shut=1}} END{{exit !shut}}'; then echo closed=yes
elif root iptables -S INPUT 2>/dev/null | grep -qE -e '^-P INPUT DROP' -e '^-A INPUT -j (DROP|REJECT)'; then echo closed=yes; fi
exit 0"#
    );
    format!("sh -c {}", shell_quote(&script))
}

fn read_facts(text: &str) -> Facts {
    let mut facts = Facts::default();
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        let value = value.trim();
        match key {
            "id" => facts.id = value.to_string(),
            "system" => facts.system = value.to_string(),
            "systemd" => facts.systemd = true,
            "root" => facts.root = true,
            "tunnel" => facts.tunnel = true,
            "other" => facts.others.push(value.to_string()),
            "udp" => facts.udp.extend(value.parse::<u16>()),
            "address" => facts.addresses.extend(Net::parse(value).map(|net| net.network())),
            "route" => facts.routes.extend(Net::parse(value)),
            "firewall" => facts.firewall = Some(value.to_string()),
            "closed" => facts.closed = true,
            _ => {}
        }
    }
    facts
}

/// Ranges that home routers and clouds rarely use come first.
fn free_subnet(used: &[Net]) -> Option<Net> {
    let ten = (8..=250).step_by(11).map(|third| Ipv4Addr::new(10, third, 0, 0));
    let others = (20..=31).map(|second| Ipv4Addr::new(172, second, 200, 0)).chain((200..=250).map(|third| Ipv4Addr::new(192, 168, third, 0)));
    ten.chain(others).map(|address| Net { address, bits: 24 }).find(|net| !used.iter().any(|other| other.overlaps(net)))
}

fn finding(level: Level, title: &str, detail: impl Into<String>, items: Vec<String>) -> Finding {
    Finding { level, title: title.to_string(), detail: detail.into(), items }
}

/// `taken`: the ranges of the other gateways. A device may use both.
fn judge(facts: &Facts, plan: &Plan, server: &Server, taken: &[Net]) -> GatewayCheck {
    let mut findings = Vec::new();
    let mut say = |good: bool, title: &str, fine: String, bad: String| {
        findings.push(if good { finding(Level::Fine, title, fine, vec![]) } else { finding(Level::Bad, title, bad, vec![]) });
    };
    let system = if facts.system.is_empty() { "an unknown system" } else { &facts.system };
    say(
        matches!(facts.id.as_str(), "debian" | "ubuntu") && facts.systemd,
        "System",
        format!("{system}, with systemd"),
        if facts.systemd { format!("The server runs {system}. The app installs a gateway only on Debian and Ubuntu.") } else { "The gateway runs as a systemd service, and this server does not use systemd.".to_string() },
    );
    say(
        facts.root,
        "Rights",
        format!("{} may work as root", server.username),
        format!("The user {} may not use sudo without a password: allow that in /etc/sudoers.d, or let the app sign in as root.", server.username),
    );
    say(
        facts.tunnel,
        "Tunnel device",
        "/dev/net/tun can be used".to_string(),
        "The server has no /dev/net/tun. Some cheap virtual servers lack it. Your provider may be able to turn it on.".to_string(),
    );
    // Without root its folder cannot be read, and "none" would be a guess.
    if facts.root {
        findings.push(match facts.others.is_empty() {
            true => finding(Level::Fine, "Another VPN", "No other OpenVPN is set up here", vec![]),
            false => finding(Level::Bad, "An OpenVPN is already set up", "The app does not change one that it did not make. Remove it first if you no longer need it. A gateway of this app may belong to another computer.", facts.others.clone()),
        });
    }
    let port = plan.port;
    findings.push(match facts.udp.contains(&port) {
        false => finding(Level::Fine, "Port", format!("UDP {port} is free"), vec![]),
        true => finding(Level::Bad, "The port is in use", format!("Another program already uses UDP {port}. Choose another port."), vec![]),
    });

    let here: Vec<Net> = facts.addresses.iter().chain(&facts.routes).copied().collect();
    let used: Vec<Net> = here.iter().chain(taken).chain(&plan.routes).copied().chain([PODS, SERVICES]).collect();
    let subnet = plan.subnet.or_else(|| free_subnet(&used));
    findings.push(match subnet {
        None => finding(Level::Bad, "No free range for the devices", "All ranges that the app knows are in use. Go back and enter one yourself.", vec![]),
        Some(subnet) => {
            let meets: Vec<String> = used.iter().filter(|net| net.overlaps(&subnet)).map(Net::to_string).collect();
            match meets.is_empty() {
                true => finding(Level::Fine, "Addresses for your devices", format!("{subnet} is free. The gateway gets {}.", first(&subnet)), vec![]),
                false => finding(Level::Bad, "The range for the devices is in use", format!("{subnet} overlaps a network of this server, of a cluster or of another gateway. Leave the field empty, and the app chooses a free one."), meets),
            }
        }
    });
    let unreached: Vec<String> = plan.routes.iter().filter(|route| !here.iter().any(|net| net.overlaps(route))).map(Net::to_string).collect();
    if !unreached.is_empty() {
        findings.push(finding(Level::Warning, "Private network", "The server has no address in it and no route to it, so it may not reach it.", unreached));
    } else if !plan.routes.is_empty() {
        findings.push(finding(Level::Fine, "Private network", "The server is connected to it", vec![]));
    }

    let own = server.host.parse::<Ipv4Addr>().ok().filter(|_| server.jump_server_id.is_none());
    if let Some(address) = own.filter(|address| plan.routes.iter().any(|route| route.contains(&Net { address: *address, bits: 32 }))) {
        let port = server.port;
        findings.push(finding(Level::Warning, "SSH through the VPN", format!("The app reaches this server at {address}, which is in the private network. A connected computer may then go through the VPN, where port {port} is closed. Open port {port} for devices on the Gateway tab before you connect, or save the server with its public address."), vec![]));
    }

    findings.push(match (&facts.firewall, facts.closed) {
        (Some(name), _) => finding(Level::Fine, "Firewall", format!("{name} is on. The app opens UDP {port} in it."), vec![]),
        (None, true) => finding(Level::Warning, "Firewall", format!("The server has firewall rules of its own that the app does not change. Open UDP {port} in them, and the ports 80 and 443 for the interface tun-deploy."), vec![]),
        (None, false) => finding(Level::Fine, "Firewall", "No firewall was found on the server that closes the port", vec![]),
    });
    if let Some(address) = plan.endpoint.parse::<Ipv4Addr>().ok().filter(|address| address.is_private() || address.is_loopback()) {
        findings.push(finding(Level::Warning, "Public address", format!("{address} is a private address. Only devices in the same network can connect to it."), vec![]));
    } else if server.jump_server_id.is_some() && plan.endpoint == server.host {
        findings.push(finding(Level::Warning, "Public address", "The app reaches this server through a jump server. Make sure that devices reach this address directly.", vec![]));
    }
    findings.push(finding(
        Level::Warning,
        "The firewall of your provider",
        format!("It cannot be seen from the server. If there is one in the control panel of your provider, open UDP port {port} there for everybody, and nothing else for the VPN."),
        vec![],
    ));
    findings.sort_by_key(|finding| finding.level);
    let ready = findings.iter().all(|finding| finding.level != Level::Bad);
    GatewayCheck { subnet: subnet.map(|net| net.to_string()), findings, ready, files: Vec::new() }
}

pub async fn check(session: &SshSession, server: &Server, plan: &Plan, taken: &[Net]) -> Result<GatewayCheck, String> {
    let output = tokio::time::timeout(ANSWER_WITHIN, session.execute_full(&facts_command()))
        .await
        .map_err(|_| "The server did not finish the check in time.".to_string())?
        .map_err(map_err)?;
    let facts = read_facts(&output.stdout);
    if facts.id.is_empty() && facts.system.is_empty() && facts.udp.is_empty() {
        return Err("The server gave no readable answer to the check.".to_string());
    }
    Ok(judge(&facts, plan, server, taken))
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/gateway/check.rs"]
mod tests;
