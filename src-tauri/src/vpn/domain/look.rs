//! Looks at what leads to a domain on the server of its gateway. Changes nothing.

use crate::server::security::{Finding, Level, AS_ROOT};
use crate::ssh::{shell_quote, SshSession};
use crate::vpn::domain::is_public;
use crate::vpn::domain::lines::Proxy;
use serde::Serialize;
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DomainLook {
    pub findings: Vec<Finding>,
    /// Nothing found that leads past the rule.
    pub ready: bool,
    pub proxy: Option<Proxy>,
    /// Published by the project, so they lead past the proxy.
    pub ports: Vec<u16>,
    /// Open for everybody, but the app does not know what for.
    pub unsure: Vec<u16>,
    pub addresses: Vec<String>,
}

#[derive(Debug, Default)]
struct Facts {
    docker: bool,
    /// It is installed, but this user cannot ask it.
    docker_hidden: bool,
    rootless: bool,
    /// Docker's own rules are loaded. `None` = only root can see it.
    nat: Option<bool>,
    containers: Vec<Container>,
    /// The program that listens on port 443 or 80, outside Docker. `?` = only root can see it.
    host_proxy: Option<String>,
    /// Public ports with their program, which only root can see.
    listens: Vec<(u16, Option<String>)>,
    /// The folder of the project's Compose file, as written and without links.
    folders: Vec<String>,
    addresses: Vec<String>,
    certbot: Vec<String>,
    ended: bool,
}

#[derive(Debug, Default, Clone)]
struct Container {
    name: String,
    image: String,
    folder: String,
    /// Published for everybody.
    ports: Vec<u16>,
}

/// `~/` stays the home folder.
fn quote_folder(folder: &str) -> String {
    match folder.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", shell_quote(rest)),
        None if folder == "~" => "\"$HOME\"".to_string(),
        None => shell_quote(folder),
    }
}

fn script(folder: Option<&str>) -> String {
    let folder = folder.map(|folder| format!("cd {} 2>/dev/null && {{ echo \"folder=$(pwd)\"; echo \"folder=$(pwd -P)\"; cd /; }}\n", quote_folder(folder))).unwrap_or_default();
    let script = format!(
        r#"{AS_ROOT}
{folder}d() {{ docker "$@" 2>/dev/null || root docker "$@" 2>/dev/null; }}
if d info --format 'docker={{{{.SecurityOptions}}}}'; then
  d ps --format 'container={{{{.Names}}}}|{{{{.Image}}}}|{{{{.Label "com.docker.compose.project.working_dir"}}}}|{{{{.Ports}}}}' || exit 0
  if root true; then {{ root iptables -t nat -S; root nft list tables; }} 2>/dev/null | grep -qi docker && echo nat=yes || echo nat=no; fi
elif command -v docker >/dev/null; then echo docker_hidden=yes; fi
{{ root ss -ltnpH 2>/dev/null || ss -ltnpH; }} | awk '{{ name = "?"; if (match($0, /\(\("[^"]*"/)) name = substr($0, RSTART + 3, RLENGTH - 4); print "listens=" $4 " " name }}' | sort -u
ip -o addr show scope global 2>/dev/null | awk '{{ sub("/.*", "", $4); print "address=" $4 }}'
root sh -c 'grep -HE "^authenticator" /etc/letsencrypt/renewal/*.conf /dev/null' 2>/dev/null | sed -n 's/^\/etc\/letsencrypt\/renewal\/\(.*\)\.conf:authenticator *= */certbot=\1 /p'
echo end"#
    );
    format!("sh -c {}", shell_quote(&script))
}

/// An address on which strangers can arrive: all of them (`0.0.0.0`, `*`, `::`), or a public one.
fn takes_strangers(address: &str) -> bool {
    let address = address.split('%').next().unwrap_or_default().trim_matches(['[', ']']);
    match address.parse::<IpAddr>() {
        Ok(address) => address.is_unspecified() || is_public(&address),
        Err(_) => true,
    }
}

/// `0.0.0.0:80->80/tcp, :::8000-8002->8000-8002/tcp, 127.0.0.1:3000->3000/tcp`
fn public_ports(text: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for part in text.split(", ").filter(|part| part.ends_with("/tcp")) {
        let Some((from, _)) = part.split_once("->") else { continue };
        let Some((address, range)) = from.rsplit_once(':') else { continue };
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        if let (true, Ok(first), Ok(last)) = (takes_strangers(address), first.parse::<u16>(), last.parse::<u16>()) {
            ports.extend(first..=last);
        }
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

fn read_facts(text: &str) -> Facts {
    let mut facts = Facts::default();
    for line in text.lines() {
        if line == "end" {
            facts.ended = true;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        match key {
            "docker" => {
                facts.docker = true;
                facts.rootless = value.contains("rootless");
            }
            "nat" => facts.nat = Some(value == "yes"),
            "container" => {
                if let [name, image, folder, ports] = value.splitn(4, '|').collect::<Vec<_>>()[..] {
                    facts.containers.push(Container { name: name.into(), image: image.into(), folder: folder.into(), ports: public_ports(ports) });
                }
            }
            "docker_hidden" => facts.docker_hidden = true,
            "folder" => facts.folders.push(value.to_string()),
            "listens" => {
                let Some((local, name)) = value.split_once(' ') else { continue };
                let Some((address, Ok(port))) = local.rsplit_once(':').map(|(address, port)| (address, port.parse::<u16>())) else { continue };
                if !takes_strangers(address) {
                    continue;
                }
                if matches!(port, 80 | 443) && !name.starts_with("docker") && facts.host_proxy.as_deref().is_none_or(|known| known == "?") {
                    facts.host_proxy = Some(name.to_string());
                }
                facts.listens.push((port, (name != "?").then(|| name.to_string())));
            }
            "address" if value.parse().is_ok_and(|address| is_public(&address)) => facts.addresses.push(value.to_string()),
            "certbot" => facts.certbot.push(value.to_string()),
            _ => {}
        }
    }
    facts
}

fn which(name: &str) -> Option<Proxy> {
    let name = name.to_lowercase();
    [("nginx", Proxy::Nginx), ("openresty", Proxy::Nginx), ("traefik", Proxy::Traefik), ("caddy", Proxy::Caddy)].into_iter().find(|(part, _)| name.contains(part)).map(|(_, proxy)| proxy)
}

fn finding(level: Level, title: &str, detail: impl Into<String>, items: Vec<String>) -> Finding {
    Finding { level, title: title.to_string(), detail: detail.into(), items }
}

/// The certificate that certbot renews for this domain, and how. Its name is that of the first
/// domain in it, so one with several domains may stay unknown.
fn renews_over_http<'a>(facts: &'a Facts, domain: &str) -> Option<&'a str> {
    facts.certbot.iter().find_map(|line| {
        let (name, how) = line.split_once(' ')?;
        (name == domain && matches!(how, "webroot" | "standalone" | "nginx" | "apache")).then_some(how)
    })
}

/// `of_project`: the domain is served by a project of the app.
fn judge(facts: &Facts, domain: &str, of_project: bool, ssh_port: u16) -> DomainLook {
    let mut findings = Vec::new();
    let front = facts.containers.iter().find(|c| c.ports.contains(&443)).or_else(|| facts.containers.iter().find(|c| c.ports.contains(&80)));
    let (proxy, at) = match (front, facts.host_proxy.as_deref()) {
        (Some(container), _) => (which(&container.image).or_else(|| which(&container.name)), format!("{} ({}), in Docker", container.name, container.image)),
        (None, Some("?")) => (None, "A program listens on port 443 or 80, but this user may not see which one".to_string()),
        (None, Some(program)) => (which(program), format!("{program}, installed on the server")),
        (None, None) => (None, String::new()),
    };
    findings.push(match (proxy, at.is_empty()) {
        (Some(_), _) => finding(Level::Fine, "Proxy", at, vec![]),
        (None, false) => finding(Level::Warning, "Proxy", format!("{at}. The app has no lines for it. Any rule works that refuses everybody outside the VPN: the test decides."), vec![]),
        (None, true) => finding(Level::Warning, "Proxy", "Nothing was found that listens on port 443 or 80 of this server.", vec![]),
    });
    let published = facts.containers.iter().any(|c| !c.ports.is_empty());
    if facts.docker_hidden {
        findings.push(finding(Level::Warning, "Docker", "It is installed, but it does not run or this user may not ask it. So the app does not know which open port belongs to what.", vec![]));
    } else if facts.docker {
        findings.push(match facts.nat {
            _ if facts.rootless => finding(Level::Bad, "Docker runs without root", "It hides who a visitor is: devices on the VPN and everybody else arrive with the same address, so no rule can tell them apart.", vec![]),
            Some(false) if published => finding(Level::Bad, "Docker lost its firewall rules", "Another program emptied them, for example a reload of nftables. Every visitor now arrives with the address of Docker, so the rule would refuse your devices too. Restart Docker: its containers stop for a moment.", vec![]),
            None if published => finding(Level::Warning, "Docker", "Only root can see whether Docker shows the proxy the real address of a visitor. If your devices are refused later, look there first.", vec![]),
            _ => finding(Level::Fine, "Docker", "It shows the proxy the real address of a visitor", vec![]),
        });
    }

    let is_own = |c: &Container| facts.folders.iter().any(|folder| folder == c.folder.trim_end_matches('/'));
    let known = of_project && facts.containers.iter().any(is_own);
    if of_project && !known {
        findings.push(finding(Level::Warning, "The project does not run here", "No container of it was found, so the app does not know which open port belongs to it.", vec![]));
    }
    // Every open port, once: those of the project, and those that nobody has explained. A port of
    // another Compose project is explained only when the own project was found.
    let (mut ports, mut unsure) = (Vec::<(u16, &str)>::new(), Vec::<(u16, &str)>::new());
    for container in &facts.containers {
        let is_front = front.is_some_and(|front| front.name == container.name);
        for port in container.ports.iter().filter(|port| !(is_front && matches!(port, 80 | 443))) {
            if known && is_own(container) {
                ports.push((*port, &container.name));
            } else if !known || container.folder.is_empty() {
                unsure.push((*port, &container.name));
            }
        }
    }
    let of_docker = |port: &u16| facts.containers.iter().any(|c| c.ports.contains(port));
    for (port, name) in facts.listens.iter().filter(|(port, _)| !matches!(port, 80 | 443) && *port != ssh_port && !of_docker(port)) {
        if name.as_deref() != Some("sshd") {
            unsure.push((*port, name.as_deref().unwrap_or("program not known")));
        }
    }
    let items = |ports: &mut Vec<(u16, &str)>| {
        ports.sort_unstable();
        ports.dedup_by_key(|(port, _)| *port);
        ports.iter().map(|(port, name)| format!("{port}, {name}")).collect::<Vec<_>>()
    };
    let (own_items, unsure_items) = (items(&mut ports), items(&mut unsure));
    if !ports.is_empty() {
        findings.push(finding(Level::Bad, "Ports that everybody can reach", "They answer past the proxy and past any rule. Publish them only on the server itself, like 127.0.0.1:3000:3000, or remove them from the Compose file. Then deploy.", own_items));
    }
    if !unsure.is_empty() {
        findings.push(finding(Level::Warning, "Other open ports", "Does one of them lead to this domain? Then close it, or people walk around the rule. The domain does not count as private until you say what they are, unless a firewall closes them.", unsure_items));
    }
    findings.push(match renews_over_http(facts, domain) {
        Some(how) => finding(Level::Warning, "The certificate renews over HTTP", format!("certbot uses {how}, which needs a public website. It will stop renewing. Let it use a DNS record instead (DNS-01)."), vec![]),
        None => finding(Level::Warning, "The certificate", "If it renews over a public website (HTTP-01 or TLS-ALPN-01), it will stop renewing. Let it use a DNS record instead (DNS-01).", vec![]),
    });
    findings.push(finding(Level::Warning, "Who else calls this domain?", "Payment webhooks, CI jobs and uptime monitors from outside will be refused too.", vec![]));
    let numbers = |ports: Vec<(u16, &str)>| ports.into_iter().map(|(port, _)| port).collect();
    DomainLook { ready: findings.iter().all(|f| f.level != Level::Bad), findings, proxy, ports: numbers(ports), unsure: numbers(unsure), addresses: facts.addresses.clone() }
}

/// `folder`: that of the Compose file of the project, when there is one.
pub async fn look(session: &SshSession, domain: &str, folder: Option<&str>, ssh_port: u16) -> Result<DomainLook, String> {
    let output = session.execute_full(&script(folder)).await.map_err(|e| e.to_string())?;
    let facts = read_facts(&output.stdout);
    if !facts.ended {
        return Err("The server could not be looked at completely. Try again.".to_string());
    }
    Ok(judge(&facts, domain, folder.is_some(), ssh_port))
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/look.rs"]
mod tests;
