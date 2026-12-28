//! What is done on one server of a new cluster. Each script can run again after it was cut off.

use crate::cluster::setup::config::{self, FIREWALL_UNIT, GROUP, INSTALLER, K3S_AMD64, K3S_ARM64, K3S_VERSION};
use crate::cluster::setup::network::Role;
use crate::server::model::Server;
use crate::server::security::AS_ROOT;
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use serde::Deserialize;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Only root can write there. `owner` holds the id of the installation, so that nothing is ever
/// removed that another one made.
const FOLDER: &str = "/var/lib/deployment-app/cluster";
const END: &str = "---end---";
const NO_ROOT: &str = "77";
const SHORT: Duration = Duration::from_secs(40);
/// Downloads about 75 MB, and may wait for the automatic updates of the server.
const PREPARE_WITHIN: Duration = Duration::from_secs(20 * 60);
/// Where k3s puts the copies of its state.
const SNAPSHOTS: &str = "/var/lib/rancher/k3s/server/db/snapshots";
const STATE_WITHIN: Duration = Duration::from_secs(180);
const RECONNECT_FOR: Duration = Duration::from_secs(120);

pub struct Machine {
    pub server: Server,
    pub role: Role,
    pub address: Ipv4Addr,
    session: Mutex<Option<Arc<SshSession>>>,
}

pub struct Output {
    pub status: String,
    pub text: String,
}

/// A node as the cluster sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub address: String,
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Member {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "peerURLs", default)]
    pub peers: Vec<String>,
    #[serde(rename = "isLearner", default)]
    pub learner: bool,
}

impl Member {
    pub fn is_at(&self, address: Ipv4Addr) -> bool {
        self.peers.iter().any(|peer| *peer == format!("https://{address}:2380"))
    }
}

/// The exit status is printed at the end: a connection that breaks must not look like success.
fn wrapped(script: &str) -> String {
    let whole = format!("{AS_ROOT}\nroot true || {{ echo; echo {END}{NO_ROOT}; exit; }}\nroot sh -c {}\ncode=$?; echo; echo \"{END}$code\"", shell_quote(script));
    format!("sh -c {}", shell_quote(&whole))
}

/// Adds what the command wrote as errors to its output, but only when it failed: a warning must not
/// end up in the JSON of one that worked.
fn errors_last(command: &str) -> String {
    format!("exec 3>&1; why=$({command} 2>&1 >&3); code=$?; [ $code = 0 ] || printf '\\n%s\\n' \"$why\"; exit $code")
}

fn without_progress(text: &str) -> String {
    text.lines().filter(|line| !line.is_empty() && !line.starts_with("Waiting for ")).collect::<Vec<_>>().join("\n")
}

fn read_output(stdout: &str) -> Option<Output> {
    let (text, status) = stdout.trim_end().rsplit_once(END)?;
    Some(Output { status: status.to_string(), text: text.trim().to_string() })
}

impl Machine {
    pub fn new(server: Server, role: Role, address: Ipv4Addr) -> Self {
        Self { server, role, address, session: Mutex::new(None) }
    }

    async fn session(&self) -> Result<Arc<SshSession>, String> {
        let mut session = self.session.lock().await;
        if let Some(open) = session.as_ref().filter(|s| !s.is_closed()) {
            return Ok(open.clone());
        }
        let new = Arc::new(service::ssh_session_long_lived(&self.server).await?);
        *session = Some(new.clone());
        Ok(new)
    }

    /// Runs a script as root. When the connection is lost it connects again and repeats it.
    pub async fn root(&self, script: &str, input: &[u8], within: Duration) -> Result<Output, String> {
        let command = wrapped(script);
        let started = Instant::now();
        loop {
            let why = match self.session().await {
                Err(e) => e,
                Ok(session) => match tokio::time::timeout(within, session.execute_with_input(&command, input)).await {
                    Err(_) => "The server did not answer in time".to_string(),
                    Ok(Err(e)) => e.to_string(),
                    Ok(Ok(output)) => match read_output(&output.stdout) {
                        Some(output) if output.status == NO_ROOT => return Err(format!("The user {} may no longer become root with sudo.", self.server.username)),
                        Some(output) => return Ok(output),
                        None => "The connection was lost".to_string(),
                    },
                },
            };
            *self.session.lock().await = None;
            if started.elapsed() > RECONNECT_FOR {
                return Err(format!("No connection to {}: {why}", self.server.name));
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// A longer script. It runs as a unit of its own: when the connection is lost, or the app
    /// closed, the server still finishes it. It is sent as input, because it can hold the token
    /// and everybody on a server can read command lines.
    async fn step(&self, script: &str) -> Result<(), String> {
        let start = format!(
            r#"while systemctl is-active --quiet deployment-cluster-step; do sleep 1; done
umask 077; mkdir -p {FOLDER} && cat > {FOLDER}/step.sh || exit 1
: > {FOLDER}/log
systemd-run --quiet --wait --collect --unit=deployment-cluster-step -p StandardOutput=append:{FOLDER}/log -p StandardError=append:{FOLDER}/log sh {FOLDER}/step.sh
code=$?
tail -n 12 {FOLDER}/log
exit $code"#
        );
        // The shell has the file open, so it can go before its first command runs.
        let script = format!("rm -f {FOLDER}/step.sh\nexport LC_ALL=C DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nfail() {{ echo \"$1\"; exit 1; }}\n{script}\n");
        let output = self.root(&start, script.as_bytes(), PREPARE_WITHIN).await?;
        if output.status == "0" {
            return Ok(());
        }
        Err(if output.text.is_empty() { "The step stopped without a message.".to_string() } else { output.text })
    }

    /// Everything but the start: packages, k3s itself, its settings, the firewall table.
    pub async fn prepare(&self, id: &str, config: &str, nodes: &[Ipv4Addr]) -> Result<(), String> {
        self.step(&prepare_script(self, id, config, &config::firewall_table(nodes))).await
    }

    pub async fn start(&self) -> Result<(), String> {
        let unit = unit(self.role);
        let output = self.root(&format!("systemctl reset-failed {unit} 2>/dev/null; systemctl start --no-block {unit}"), &[], SHORT).await?;
        if output.status == "0" { Ok(()) } else { Err(format!("k3s could not be started: {}", output.text)) }
    }

    /// Takes k3s and its data away again, for an installation that never was ready. The program is
    /// kept for the next try.
    pub async fn clean(&self, id: &str) -> Result<(), String> {
        self.step(&format!("{}\ncp /usr/local/bin/k3s {FOLDER}/k3s 2>/dev/null\n{UNINSTALL}", owned(id))).await
    }

    /// Makes the first control server the only member of the state database again, and keeps the
    /// data. Only when no other one ever was ready, and what is left of those is gone: two
    /// servers that both think they are the cluster would drift apart.
    pub async fn stand_alone(&self, id: &str) -> Result<(), String> {
        self.step(&stand_alone_script(id)).await
    }

    /// Removes everything this installation put on the server.
    pub async fn take_back(&self, id: &str) -> Result<(), String> {
        let script = format!(
            r#"{}
{UNINSTALL}
systemctl disable --now deployment-cluster-firewall >/dev/null 2>&1
rm -f /etc/systemd/system/deployment-cluster-firewall.service /etc/deployment-app/cluster.nft
rm -f /etc/rancher/node/password
rmdir /etc/deployment-app /etc/rancher/node /etc/rancher 2>/dev/null
systemctl daemon-reload
nft delete table inet deployment_cluster 2>/dev/null
[ ! -e {FOLDER}/group-made ] || groupdel {GROUP}
rm -f /run/systemd/system/k3s.service.d/leave.conf /run/systemd/system/k3s-agent.service.d/leave.conf
rm -rf {FOLDER}
rmdir /var/lib/deployment-app 2>/dev/null
exit 0"#,
            owned(id)
        );
        self.step(&script).await
    }

    /// Tells a server of the cluster which others there are now.
    pub async fn let_through(&self, id: &str, nodes: &[Ipv4Addr]) -> Result<(), String> {
        self.step(&let_through_script(id, &config::firewall_table(nodes))).await
    }

    /// Where k3s signs in at its next start, when that was `old` until now.
    pub async fn follow(&self, old: Ipv4Addr, new: Ipv4Addr) -> Result<(), String> {
        self.step(&follow_script(self.address, old, new)).await
    }

    /// k3s must not come back by itself while its server leaves: it would sign up again.
    pub async fn stay_down(&self) -> Result<(), String> {
        let unit = unit(self.role);
        let folder = format!("/run/systemd/system/{unit}.service.d");
        let script = format!("mkdir -p {folder} && printf '[Service]\\nRestart=no\\n' > {folder}/leave.conf && systemctl daemon-reload");
        let output = self.root(&script, &[], SHORT).await?;
        if output.status == "0" { Ok(()) } else { Err(format!("The server could not be prepared to leave: {}", output.text)) }
    }

    /// Undoes `stay_down`.
    pub async fn come_back(&self) -> Result<(), String> {
        let script = format!("rm -f /run/systemd/system/{}.service.d/leave.conf; systemctl daemon-reload", unit(self.role));
        self.root(&script, &[], SHORT).await.map(|_| ())
    }

    /// The copy that `stand_alone` made, once the cluster works again.
    pub async fn forget_copy(&self) {
        let _ = self.root(&format!("rm -rf {FOLDER}/state-before"), &[], SHORT).await;
    }

    /// A new copy of the state database, and the join key without which it cannot be restored.
    pub async fn state(&self) -> Result<(String, Vec<u8>), String> {
        let name = format!("deployment-app-{}", uuid::Uuid::new_v4().simple());
        let output = self.root(&state_script(&name), &[], STATE_WITHIN).await?;
        let made = output.text.lines().last().and_then(|line| line.split_once(' ')).filter(|_| output.status == "0");
        let result = match made {
            None => Err(format!("k3s could not copy its state: {}", without_progress(&output.text))),
            Some((bytes, token)) => self.read_state(&name).await.and_then(|state| {
                if state.len().to_string() == bytes { Ok((token.to_string(), state)) } else { Err("The copy of the state is not complete".to_string()) }
            }),
        };
        // Left behind it would only take up room there.
        let _ = self.root(&format!("cd {SNAPSHOTS} && for f in {name}-*; do k3s etcd-snapshot delete \"$f\"; done >/dev/null 2>&1"), &[], STATE_WITHIN).await;
        result
    }

    async fn read_state(&self, name: &str) -> Result<Vec<u8>, String> {
        let script = format!("{AS_ROOT}\nroot sh -c 'exec cat {SNAPSHOTS}/{name}-*'");
        let (session, mut state) = (self.session().await?, Vec::new());
        let command = format!("sh -c {}", shell_quote(&script));
        let read = session.execute_to(&command, &mut state);
        tokio::time::timeout(PREPARE_WITHIN, read).await.map_err(|_| "The server did not answer in time".to_string())?.map_err(|e| e.to_string())?;
        Ok(state)
    }

    /// Puts a copy of the state where only root can read it, and only under its name once all of
    /// it is there.
    pub async fn put_state(&self, path: &str, state: &[u8]) -> Result<(), String> {
        let script = format!("umask 077; cat > {path}.part && [ \"$(wc -c < {path}.part)\" -eq {} ] && mv {path}.part {path}", state.len());
        let output = self.root(&script, state, PREPARE_WITHIN).await?;
        if output.status == "0" { Ok(()) } else { Err(format!("The copy could not be put on {}: {}", self.server.name, output.text)) }
    }

    /// Notes that this server is to take the place of the control servers of a cluster. The owner
    /// alone does not tell: the old control servers have the same.
    pub async fn note_as_replacement(&self, id: &str) -> Result<(), String> {
        let output = self.root(&format!("mkdir -p {FOLDER} && printf '%s %s' {} {} > {FOLDER}/replacement", shell_quote(id), self.address), &[], SHORT).await?;
        if output.status == "0" { Ok(()) } else { Err(format!("Nothing can be written on {}: {}", self.server.name, output.text)) }
    }

    /// The address with which this server was prepared to replace the control servers of the cluster.
    pub async fn replacement_for(&self, id: &str) -> Result<Option<String>, String> {
        let noted = self.root(&format!("cat {FOLDER}/replacement 2>/dev/null"), &[], SHORT).await?.text;
        Ok(noted.split_once(' ').filter(|(cluster, _)| *cluster == id).map(|(_, address)| address.to_string()))
    }

    pub async fn api_ready(&self) -> Result<bool, String> {
        let output = self.root("k3s kubectl --request-timeout=5s get --raw /readyz 2>/dev/null", &[], SHORT).await?;
        Ok(output.text == "ok")
    }

    pub async fn nodes(&self) -> Result<Vec<Node>, String> {
        read_nodes(&self.kubectl("get nodes -o json", &[], SHORT).await?)
    }

    pub async fn kubectl(&self, arguments: &str, input: &[u8], within: Duration) -> Result<String, String> {
        let output = self.root(&errors_last(&format!("k3s kubectl --request-timeout=20s {arguments}")), input, within).await?;
        if output.status == "0" { Ok(output.text) } else { Err(without_progress(&output.text)) }
    }

    /// The control servers that keep the state of the cluster, as its database etcd counts them.
    pub async fn members(&self) -> Result<Vec<Member>, String> {
        read_members(&self.etcd("list", "{}").await?)
    }

    pub async fn remove_member(&self, member: &Member) -> Result<(), String> {
        self.etcd("remove", &format!(r#"{{"ID":"{}"}}"#, member.id)).await.map(|_| ())
    }

    async fn etcd(&self, what: &str, body: &str) -> Result<String, String> {
        let script = format!(
            "cd /var/lib/rancher/k3s/server/tls/etcd && curl -fsS -m 10 --cacert server-ca.crt --cert client.crt --key client.key https://127.0.0.1:2382/v3/cluster/member/{what} -X POST -d {} 2>&1",
            shell_quote(body)
        );
        let output = self.root(&script, &[], SHORT).await?;
        if output.status == "0" { Ok(output.text) } else { Err(format!("The state database did not answer: {}", output.text)) }
    }

    pub async fn reaches(&self, address: Ipv4Addr, port: u16) -> Result<bool, String> {
        let script = format!("for i in 1 2 3; do timeout 4 bash -c '</dev/tcp/{address}/{port}' 2>/dev/null && echo yes && break; sleep 1; done");
        Ok(self.root(&script, &[], SHORT).await?.text == "yes")
    }

    /// The last errors k3s wrote, each once.
    pub async fn last_errors(&self) -> String {
        let script = format!(
            r#"journalctl -u {} -n 600 --no-pager -o cat | grep -E 'level=(fatal|error)' | sed 's/^time="[^"]*" //' | tail -n 40 | awk '!seen[$0]++' | tail -n 4 | cut -c1-400"#,
            unit(self.role)
        );
        self.root(&script, &[], SHORT).await.map(|output| output.text).unwrap_or_default()
    }
}

pub fn unit(role: Role) -> &'static str {
    match role {
        Role::Control => "k3s",
        Role::Worker => "k3s-agent",
    }
}

fn stand_alone_script(id: &str) -> String {
    format!(
        r#"[ "$(cat {FOLDER}/owner 2>/dev/null)" = {} ] || fail 'This server does not belong to the cluster.'
db=/var/lib/rancher/k3s/server/db
systemctl stop k3s
if [ ! -d {FOLDER}/state-before ]; then
  rm -rf {FOLDER}/state-copy
  cp -a $db {FOLDER}/state-copy && mv {FOLDER}/state-copy {FOLDER}/state-before || fail 'The state of the cluster could not be copied. Nothing was changed.'
fi
rm -f $db/reset-flag
timeout 180 /usr/local/bin/k3s server --cluster-reset > {FOLDER}/reset.log 2>&1
if ! grep -q 'membership has been reset' {FOLDER}/reset.log; then
  grep -E 'level=(fatal|error)' {FOLDER}/reset.log | tail -n 4 | cut -c1-400
  fail 'The state database could not be reset. A copy of it is in {FOLDER}/state-before.'
fi
rm -f {FOLDER}/reset.log
systemctl start --no-block k3s"#,
        shell_quote(id)
    )
}

fn let_through_script(id: &str, firewall: &str) -> String {
    format!(
        r#"[ "$(cat {FOLDER}/owner 2>/dev/null)" = {} ] || fail 'This server does not belong to the cluster.'
cat > /etc/deployment-app/cluster.nft.new <<'TABLE_END' || exit 1
{firewall}TABLE_END
nft -c -f /etc/deployment-app/cluster.nft.new || fail 'The new firewall rules are not valid. The old ones stay.'
mv /etc/deployment-app/cluster.nft.new /etc/deployment-app/cluster.nft
systemctl restart deployment-cluster-firewall || fail 'The firewall rules could not be loaded.'"#,
        shell_quote(id)
    )
}

/// Prints the size of the copy and the join key. The key of the server's file has the checksum of
/// the cluster in front, which a new server cannot check.
fn state_script(name: &str) -> String {
    format!(
        r#"out=$(k3s etcd-snapshot save --name {name} 2>&1) || {{ echo "$out" | grep -v level=warning | tail -n 4; exit 1; }}
bytes=$(cat {SNAPSHOTS}/{name}-* | wc -c)
[ "$bytes" -gt 0 ] || {{ echo 'It made no file.'; exit 1; }}
echo "$bytes $(sed 's/^K10.*::server://' /var/lib/rancher/k3s/server/token)""#
    )
}

fn follow_script(own: Ipv4Addr, old: Ipv4Addr, new: Ipv4Addr) -> String {
    let line = if own == new { "cluster-init: true".to_string() } else { format!("server: https://{new}:6443") };
    format!(
        r#"file=/etc/rancher/k3s/config.yaml
grep -Fxq 'server: https://{old}:6443' $file || exit 0
(umask 077; awk '$0 == "server: https://{old}:6443" {{ print "{line}"; next }} {{ print }}' $file > $file.new) && [ -s $file.new ] && mv $file.new $file || fail 'The settings of k3s could not be changed.'"#
    )
}

fn owned(id: &str) -> String {
    format!("[ \"$(cat {FOLDER}/owner 2>/dev/null)\" = {} ] || exit 0", shell_quote(id))
}

/// The script of k3s first. It is missing when the installation was cut off early.
const UNINSTALL: &str = r#"for u in k3s-uninstall.sh k3s-agent-uninstall.sh; do [ ! -x /usr/local/bin/$u ] || /usr/local/bin/$u; done
systemctl disable --now k3s k3s-agent 2>/dev/null
rm -rf /etc/rancher/k3s /var/lib/rancher/k3s /usr/local/bin/k3s
rmdir /etc/rancher /var/lib/rancher 2>/dev/null
[ ! -e /etc/rancher/k3s ] && [ ! -e /var/lib/rancher/k3s ] || fail 'k3s could not be removed completely.'"#;

fn prepare_script(machine: &Machine, id: &str, config: &str, firewall: &str) -> String {
    let role = match machine.role {
        Role::Control => "server",
        Role::Worker => "agent",
    };
    let user = match machine.role {
        Role::Control if machine.server.username != "root" => format!("usermod -aG {GROUP} {} || exit 1", shell_quote(&machine.server.username)),
        _ => String::new(),
    };
    let version = K3S_VERSION.replace('+', "%2B");
    format!(
        r#"if [ "$(cat {FOLDER}/owner 2>/dev/null)" != {id} ]; then
  for f in /usr/local/bin/k3s /etc/rancher/k3s /var/lib/rancher/k3s; do
    [ ! -e $f ] || fail "Kubernetes is already on this server ($f). Nothing was changed."
  done
  printf %s {id} > {FOLDER}/owner || exit 1
fi
need=
command -v nft >/dev/null || need="$need nftables"
command -v curl >/dev/null || need="$need curl"
[ -s /etc/ssl/certs/ca-certificates.crt ] || need="$need ca-certificates"
if [ -n "$need" ]; then
  apt-get -q -o DPkg::Lock::Timeout=300 update
  apt-get -q -y --no-install-recommends --no-remove -o DPkg::Lock::Timeout=300 install $need || fail "These packages could not be installed:$need"
fi
case $(uname -m) in
  x86_64) sum={K3S_AMD64} file=k3s;;
  aarch64) sum={K3S_ARM64} file=k3s-arm64;;
  *) fail 'k3s does not run on this processor.';;
esac
right() {{ echo "$sum  $1" | sha256sum -c --status 2>/dev/null; }}
if ! right /usr/local/bin/k3s; then
  if ! right {FOLDER}/k3s; then
    curl -fsSL --retry 3 --connect-timeout 20 -o {FOLDER}/k3s "https://github.com/k3s-io/k3s/releases/download/{version}/$file" || fail 'k3s could not be downloaded from github.com.'
    right {FOLDER}/k3s || {{ rm -f {FOLDER}/k3s; fail 'The checksum of the downloaded k3s is wrong. It was deleted.'; }}
  fi
  install -m 755 {FOLDER}/k3s /usr/local/bin/k3s || exit 1
fi
rm -f {FOLDER}/k3s
getent group {GROUP} >/dev/null || {{ groupadd --system {GROUP} && : > {FOLDER}/group-made || exit 1; }}
{user}
interface=$(ip -4 -o addr show | awk -v wanted={address} '{{ split($4, part, "/"); if (part[1] == wanted) {{ print $2; exit }} }}')
[ -n "$interface" ] || fail 'The server no longer has the address {address}.'
mkdir -p /etc/rancher/k3s /etc/deployment-app
(umask 077; cat > /etc/rancher/k3s/config.yaml) <<'CONFIG_END' || exit 1
{config}CONFIG_END
echo "flannel-iface: $interface" >> /etc/rancher/k3s/config.yaml
cat > /etc/deployment-app/cluster.nft <<'TABLE_END' || exit 1
{firewall}TABLE_END
cat > /etc/systemd/system/deployment-cluster-firewall.service <<'UNIT_END' || exit 1
{FIREWALL_UNIT}UNIT_END
systemctl daemon-reload
systemctl enable deployment-cluster-firewall 2>/dev/null
systemctl restart deployment-cluster-firewall || fail 'The firewall rules could not be loaded.'
cat > {FOLDER}/install.sh <<'INSTALLER_END' || exit 1
{INSTALLER}
INSTALLER_END
INSTALL_K3S_SKIP_DOWNLOAD=true INSTALL_K3S_SKIP_START=true INSTALL_K3S_SKIP_SELINUX_RPM=true sh {FOLDER}/install.sh {role} || exit 1
rm -f {FOLDER}/install.sh"#,
        id = shell_quote(id),
        address = machine.address,
    )
}

fn read_nodes(json: &str) -> Result<Vec<Node>, String> {
    // kubectl calls the list "List", which `NodeList` does not accept.
    #[derive(Deserialize)]
    struct Nodes {
        items: Vec<k8s_openapi::api::core::v1::Node>,
    }
    let list: Nodes = serde_json::from_str(json).map_err(|e| format!("The cluster's answer could not be read: {e}"))?;
    Ok(list
        .items
        .into_iter()
        .map(|node| {
            let status = node.status.unwrap_or_default();
            Node {
                name: node.metadata.name.unwrap_or_default(),
                address: status.addresses.unwrap_or_default().into_iter().find(|a| a.type_ == "InternalIP").map(|a| a.address).unwrap_or_default(),
                ready: status.conditions.unwrap_or_default().iter().any(|c| c.type_ == "Ready" && c.status == "True"),
            }
        })
        .collect())
}

fn read_members(json: &str) -> Result<Vec<Member>, String> {
    #[derive(Deserialize)]
    struct Members {
        members: Vec<Member>,
    }
    serde_json::from_str::<Members>(json).map(|list| list.members).map_err(|e| format!("The state database's answer could not be read: {e}"))
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/remote.rs"]
mod tests;
