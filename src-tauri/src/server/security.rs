//! How safe a server is set up: what is open, how people can sign in, what is out of date. The
//! check only reads.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::server::model::Server;
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use futures::StreamExt;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;
use tauri::State;

const SECTION: &str = "---section---";
const ANSWER_WITHIN: Duration = Duration::from_secs(90);
const OLD_LISTS_DAYS: i64 = 7;

/// Services that must not be open to everybody.
pub(crate) const PRIVATE_PORTS: &[(u16, &str)] = &[
    (1433, "SQL Server"),
    (2375, "Docker without a password"),
    (2379, "etcd"),
    (3306, "MySQL"),
    (5432, "PostgreSQL"),
    (5672, "RabbitMQ"),
    (5984, "CouchDB"),
    (6379, "Redis"),
    (8086, "InfluxDB"),
    (9042, "Cassandra"),
    (9200, "Elasticsearch"),
    (11211, "Memcached"),
    (15672, "RabbitMQ management"),
    (27017, "MongoDB"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Bad,
    Warning,
    /// It could not be found out.
    Unknown,
    Fine,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub level: Level,
    pub title: String,
    pub detail: String,
    /// What it is about, one by one.
    pub items: Vec<String>,
}

fn finding(level: Level, title: &str, detail: impl Into<String>) -> Finding {
    Finding { level, title: title.to_string(), detail: detail.into(), items: Vec::new() }
}

/// Runs what follows as root when the user may do that without a password.
pub(crate) const AS_ROOT: &str = "if [ \"$(id -u)\" = 0 ]; then root() { \"$@\"; }; elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then root() { sudo -n \"$@\"; }; else root() { return 1; }; fi; PATH=$PATH:/usr/sbin:/sbin";

fn command() -> String {
    let script = format!(
        r#"{AS_ROOT}
if command -v apt-get >/dev/null 2>&1; then
  echo apt; echo $(( ($(date +%s) - $(stat -c %Y /var/lib/apt/lists 2>/dev/null || echo 0)) / 86400 ))
  LC_ALL=C apt-get -s -o Debug::NoLocking=true dist-upgrade 2>/dev/null | grep '^Inst'
elif command -v dnf >/dev/null 2>&1; then
  echo dnf; LC_ALL=C dnf -q -C check-update 2>/dev/null | grep -E '^[^ ]+\.[^ ]+ +[^ ]+ +[^ ]+'
elif command -v apk >/dev/null 2>&1; then
  echo apk; apk version -l '<' 2>/dev/null | tail -n +2
fi
echo '{SECTION}'
[ -e /var/run/reboot-required ] && echo yes
echo '{SECTION}'
root sshd -T 2>/dev/null
echo '{SECTION}'
{{ root ss -Hltnp 2>/dev/null || ss -Hltn 2>/dev/null || netstat -ltn 2>/dev/null; }}
echo '{SECTION}'
if command -v ufw >/dev/null 2>&1; then echo ufw; LC_ALL=C root ufw status 2>/dev/null | head -n 1; fi
if command -v firewall-cmd >/dev/null 2>&1; then echo firewalld; LC_ALL=C root firewall-cmd --state 2>&1 | head -n 1; fi
echo '{SECTION}'
root iptables -S INPUT 2>/dev/null
root nft list ruleset 2>/dev/null | grep -A 2 'hook input'
exit 0"#
    );
    format!("sh -c {}", shell_quote(&script))
}

/// The title of the finding about them.
pub(crate) const UPDATES: &str = "System updates";

fn updates(text: &str) -> Finding {
    const TITLE: &str = UPDATES;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(manager) = lines.next() else {
        return finding(Level::Unknown, TITLE, "The package manager of this system is not known to the app.");
    };
    let age = if manager == "apt" { lines.next().and_then(|l| l.parse::<i64>().ok()) } else { None };
    let packages: Vec<&str> = lines.collect();
    let security = packages.iter().filter(|l| l.contains("-security") || l.contains("Security")).count();
    let old = match age {
        Some(days) if days > OLD_LISTS_DAYS => format!(" The server last looked for updates {days} days ago, so there may be more."),
        _ => String::new(),
    };
    if security > 0 {
        finding(Level::Bad, TITLE, format!("{} updates are waiting, {security} of them fix security problems.{old}", packages.len()))
    } else if !packages.is_empty() {
        finding(Level::Warning, TITLE, format!("{} updates are waiting.{old}", packages.len()))
    } else if !old.is_empty() {
        finding(Level::Warning, TITLE, format!("No update is known.{old}"))
    } else {
        finding(Level::Fine, TITLE, "Up to date.")
    }
}

fn sign_in(text: &str) -> Vec<Finding> {
    let settings: HashMap<&str, &str> = text.lines().filter_map(|l| l.trim().split_once(' ')).collect();
    let (Some(password), Some(root)) = (settings.get("passwordauthentication"), settings.get("permitrootlogin")) else {
        return vec![finding(
            Level::Unknown,
            "SSH sign-in",
            "The settings of the SSH server can only be read by root, or a user with sudo without a password.",
        )];
    };
    let typed = settings.get("kbdinteractiveauthentication") == Some(&"yes") && settings.get("usepam") == Some(&"yes");
    let passwords = *password == "yes" || typed;
    vec![
        if passwords {
            finding(Level::Warning, "Sign-in with a password", "Allowed. Passwords can be guessed: sign in with a key, then set PasswordAuthentication and KbdInteractiveAuthentication to no.")
        } else {
            finding(Level::Fine, "Sign-in with a password", "Not allowed, only with a key.")
        },
        match *root {
            "no" => finding(Level::Fine, "Sign-in as root", "Not allowed."),
            "yes" if passwords => finding(Level::Bad, "Sign-in as root", "Allowed with a password. This is what attackers try first."),
            _ => finding(Level::Warning, "Sign-in as root", "Allowed with a key. A user of its own with sudo leaves a better trail."),
        },
    ]
}

/// Ports that listen on every address, with the program's name when it is known.
fn open_ports(text: &str) -> BTreeMap<u16, String> {
    let mut ports = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some((address, port)) = fields.get(3).and_then(|local| local.rsplit_once(':')) else { continue };
        let address = address.trim_matches(['[', ']']);
        let address = address.split('%').next().unwrap_or(address);
        if address.starts_with("127.") || address.starts_with("::ffff:127.") || address == "::1" {
            continue;
        }
        let Ok(port) = port.parse() else { continue };
        let program = line.split("((\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or_default();
        let known: &mut String = ports.entry(port).or_default();
        if known.is_empty() {
            *known = program.to_string();
        }
    }
    ports
}

fn firewall(named: &str, rules: &str) -> Finding {
    const TITLE: &str = "Firewall";
    let docker = " Ports that Docker publishes go around it.";
    if named.contains("Status: active") || named.lines().any(|l| l.trim() == "running") {
        return finding(Level::Fine, TITLE, format!("On.{docker}"));
    }
    let drops = rules.contains("-P INPUT DROP") || rules.contains("-P INPUT REJECT") || rules.contains("policy drop");
    if drops {
        return finding(Level::Fine, TITLE, format!("On: what is not allowed is dropped.{docker}"));
    }
    if named.contains("Status: inactive") || named.contains("not running") || rules.contains("-P INPUT ACCEPT") {
        return finding(Level::Warning, TITLE, "Off on the server. The provider may have one in front of it, which cannot be seen from here.");
    }
    finding(Level::Unknown, TITLE, "Its state could not be read. That needs root, or a user with sudo without a password, and ufw, firewalld, iptables or nft on the server.")
}

fn port_name(port: u16, program: &str) -> String {
    if program.is_empty() { port.to_string() } else { format!("{port} ({program})") }
}

/// `answering` are the ports that this computer could connect to; `None` when it cannot try.
fn ports(open: &BTreeMap<u16, String>, answering: Option<&BTreeSet<u16>>) -> Vec<Finding> {
    // The SSH server itself listens, so an empty list was not read.
    if open.is_empty() {
        return vec![finding(Level::Unknown, "Open ports", "The list of open ports could not be read: the server has neither ss nor netstat.")];
    }
    let mut findings = Vec::new();
    let private = |port: &u16| PRIVATE_PORTS.iter().find(|(p, _)| p == port).map(|(_, name)| *name);
    for (port, name) in open.keys().filter_map(|port| Some((*port, private(port)?))) {
        findings.push(match answering {
            Some(answering) if answering.contains(&port) => finding(
                Level::Bad,
                &format!("{name} is reachable"),
                format!("Port {port} answers this computer. Unless a rule allows only your address, everybody can try to sign in. Publish it as 127.0.0.1:{port}, or not at all."),
            ),
            Some(_) => finding(Level::Fine, &format!("{name} is closed off"), format!("Port {port} listens on every address, but something in front of it blocks it.")),
            None => finding(
                Level::Warning,
                &format!("{name} listens on every address"),
                format!("Port {port}. This server is behind a jump server, so whether others can reach it cannot be tried from here."),
            ),
        });
    }
    let list = |ports: Vec<String>| if ports.is_empty() { "none".to_string() } else { ports.join(", ") };
    findings.push(match answering {
        Some(answering) => finding(
            Level::Fine,
            "Open ports",
            format!("Reachable from this computer: {}.", list(open.iter().filter(|(p, _)| answering.contains(p)).map(|(p, n)| port_name(*p, n)).collect())),
        ),
        None => finding(Level::Fine, "Open ports", format!("Listening on every address: {}.", list(open.iter().map(|(p, n)| port_name(*p, n)).collect()))),
    });
    findings
}

fn read(output: &str) -> (Vec<Finding>, BTreeMap<u16, String>) {
    let parts: Vec<&str> = output.split(SECTION).collect();
    let part = |index: usize| parts.get(index).copied().unwrap_or_default();
    let mut findings = vec![updates(part(0))];
    if part(1).contains("yes") {
        findings.push(finding(Level::Warning, "Restart needed", "An update is installed but only works after the server was restarted."));
    }
    findings.extend(sign_in(part(2)));
    findings.push(firewall(part(4), part(5)));
    (findings, open_ports(part(3)))
}

/// Which ports of the server answer this computer. Nothing is sent to them.
async fn answering(server: &Server, open: &BTreeMap<u16, String>) -> BTreeSet<u16> {
    futures::stream::iter(open.keys().copied())
        .map(|port| async move {
            let connect = tokio::net::TcpStream::connect((server.host.as_str(), port));
            matches!(tokio::time::timeout(Duration::from_secs(3), connect).await, Ok(Ok(_))).then_some(port)
        })
        .buffer_unordered(16)
        .filter_map(|port| async move { port })
        .collect()
        .await
}

pub(crate) async fn check(session: &SshSession, server: &Server) -> Result<Vec<Finding>, String> {
    let output = tokio::time::timeout(ANSWER_WITHIN, session.execute_full(&command()))
        .await
        .map_err(|_| "The server did not answer in time".to_string())?
        .map_err(map_err)?;
    let (mut findings, open) = read(&output.stdout);
    let reachable = match server.jump_server_id {
        None => Some(answering(server, &open).await),
        Some(_) => None,
    };
    findings.extend(ports(&open, reachable.as_ref()));
    findings.sort_by_key(|f| f.level);
    Ok(findings)
}

#[tauri::command]
pub async fn security_check(pool: State<'_, DbPool>, server_id: String) -> CmdResult<Vec<Finding>> {
    let server = service::find(pool.inner(), &server_id).await?;
    let session = service::ssh_session_long_lived(&server).await?;
    check(&session, &server).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(findings: &[Finding], title: &str) -> Level {
        findings.iter().find(|f| f.title == title).unwrap_or_else(|| panic!("{title}: {findings:?}")).level
    }

    #[test]
    fn a_careless_server_gets_told() {
        let s = SECTION;
        let output = format!(
            "apt\n2\nInst openssl [3.0.1] (3.0.2 Ubuntu:24.04/noble-security [amd64])\nInst vim [1] (2 Ubuntu:24.04/noble-updates [amd64])\n{s}\nyes\n{s}\npermitrootlogin yes\npasswordauthentication yes\n{s}\n\
LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\nLISTEN 0 128 127.0.0.1:6379 0.0.0.0:*\nLISTEN 0 128 *:5432 *:* users:((\"docker-proxy\",pid=9,fd=4))\nLISTEN 0 9 127.0.0.53%lo:53 0.0.0.0:*\n{s}\nufw\nStatus: inactive\n{s}\n"
        );
        let (findings, open) = read(&output);
        assert!(findings[0].detail.starts_with("2 updates are waiting, 1 of them"));
        assert_eq!(level(&findings, "System updates"), Level::Bad);
        assert_eq!(level(&findings, "Restart needed"), Level::Warning);
        assert_eq!(level(&findings, "Sign-in as root"), Level::Bad);
        assert_eq!(level(&findings, "Firewall"), Level::Warning);
        assert_eq!(open, BTreeMap::from([(22, "sshd".to_string()), (5432, "docker-proxy".to_string())]));

        let reachable = ports(&open, Some(&BTreeSet::from([22, 5432])));
        assert_eq!(level(&reachable, "PostgreSQL is reachable"), Level::Bad);
        assert_eq!(level(&ports(&open, Some(&BTreeSet::from([22]))), "PostgreSQL is closed off"), Level::Fine);
        assert_eq!(level(&ports(&BTreeMap::new(), Some(&BTreeSet::new())), "Open ports"), Level::Unknown);
        assert_eq!(level(&ports(&open, None), "PostgreSQL listens on every address"), Level::Warning);
    }

    #[test]
    fn what_cannot_be_read_is_not_called_fine() {
        let (findings, _) = read(&[""; 6].join(SECTION));
        for title in ["System updates", "SSH sign-in", "Firewall"] {
            assert_eq!(level(&findings, title), Level::Unknown);
        }
        let (findings, _) = read(&["apt\n0\n", "", "permitrootlogin no\npasswordauthentication no\nkbdinteractiveauthentication no\n", "", "", "-P INPUT DROP\n"].join(SECTION));
        assert!(findings.iter().all(|f| f.level == Level::Fine), "{findings:?}");
    }
}
