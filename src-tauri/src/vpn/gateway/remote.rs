//! What is done on the server. Each script can run again after it was cut off, and touches only a
//! gateway with the same id.

use crate::server::model::Server;
use crate::server::root::{Output, RootShell};
use crate::ssh::shell_quote;
use crate::vpn::config::{self, FILES, SERVICE, SOCKET, TUNNEL};
use crate::vpn::firewall;
use crate::vpn::model::{Device, Gateway};
use crate::vpn::pki::Signed;
use std::time::Duration;

/// Only root can write there. `owner` holds the id of the gateway; `ufw` and `firewalld` the lines
/// that the app added to them.
const FOLDER: &str = "/var/lib/deployment-app/vpn";
/// Certificates and settings of a gateway that ran, while new ones are tried.
const BEFORE: &str = "/var/lib/deployment-app/vpn/before";
const FIREWALL_SERVICE: &str = "deployment-vpn-firewall";
const FORWARDING: &str = "/etc/sysctl.d/60-deployment-vpn.conf";
const SHORT: Duration = Duration::from_secs(40);
const STEP_WITHIN: Duration = Duration::from_secs(5 * 60);
/// May wait for the automatic updates of the server.
const PACKAGES_WITHIN: Duration = Duration::from_secs(15 * 60);

pub struct Remote {
    shell: RootShell,
    id: String,
}

/// `keep` runs for each line in the file that is no longer wanted, `add` for each new one.
fn sync(name: &str, lines: &[String], known: &str, add: &str, remove: &str) -> String {
    let wanted = lines.iter().map(|line| shell_quote(line)).collect::<Vec<_>>().join(" ");
    format!(
        r#"touch {FOLDER}/{name} || exit 1
  printf '%s\n' {wanted} > {FOLDER}/{name}.wanted
  grep -vxFf {FOLDER}/{name}.wanted {FOLDER}/{name} > {FOLDER}/{name}.old
  while read -r line; do {remove}; done < {FOLDER}/{name}.old
  while read -r line; do
    grep -qxF -- "$line" {FOLDER}/{name} || {{ {known} && continue; printf '%s\n' "$line" >> {FOLDER}/{name}; }}
    {add} || fail 'The firewall {name} refused a rule for the VPN.'
  done < {FOLDER}/{name}.wanted
  grep -xFf {FOLDER}/{name}.wanted {FOLDER}/{name} > {FOLDER}/{name}.new; mv {FOLDER}/{name}.new {FOLDER}/{name}
  rm -f {FOLDER}/{name}.wanted {FOLDER}/{name}.old"#
    )
}

/// A rule that stays must not look removed. `ufw` refuses, for example, when something else
/// emptied its rules, until it is loaded again.
const UFW_REMOVE: &str = r#"ufw delete $line </dev/null >/dev/null 2>&1 || fail "ufw did not take back the rule: $line. Run sudo ufw reload, then try again.""#;
/// Both what is saved and what is in use, because a reload would cut off connections. One that is
/// stopped keeps its rules, and would open the port again at its next start.
const FIREWALLD_REMOVE: &str = r#"undo=$(printf %s "$line" | sed 's/--add/--remove/')
  if firewall-cmd --state </dev/null >/dev/null 2>&1; then
    firewall-cmd --permanent $undo </dev/null >/dev/null 2>&1 || fail "firewalld did not take back the rule: $line"
    firewall-cmd $undo </dev/null >/dev/null 2>&1
  else
    firewall-offline-cmd $undo </dev/null >/dev/null 2>&1 || fail "firewalld did not take back the rule: $line"
  fi"#;

impl Remote {
    pub fn new(server: Server, gateway_id: &str) -> Self {
        Self { shell: RootShell::new(server, "deployment-vpn-step", FOLDER), id: gateway_id.to_string() }
    }

    fn owned(&self) -> String {
        format!("[ \"$(cat {FOLDER}/owner 2>/dev/null)\" = {} ] || fail 'This server does not have this gateway.'", shell_quote(&self.id))
    }

    pub async fn packages(&self) -> Result<(), String> {
        self.shell.step(&self.packages_script(), PACKAGES_WITHIN).await
    }

    fn packages_script(&self) -> String {
        let id = shell_quote(&self.id);
        format!(
            r#"if [ "$(cat {FOLDER}/owner 2>/dev/null)" != {id} ]; then
  for f in /etc/openvpn/*.conf /etc/openvpn/server/*.conf /etc/openvpn/client/*.conf {FOLDER}/owner; do
    [ ! -e "$f" ] || fail "An OpenVPN is already set up on this server ($f). Nothing was changed."
  done
  printf %s {id} > {FOLDER}/owner || exit 1
fi
need=
command -v openvpn >/dev/null || need="$need openvpn"
command -v nft >/dev/null || need="$need nftables"
if [ -n "$need" ]; then
  apt-get -q -o DPkg::Lock::Timeout=300 update
  apt-get -q -y --no-install-recommends --no-remove -o DPkg::Lock::Timeout=300 install $need || fail "These packages could not be installed:$need"
fi
[ -c /dev/net/tun ] || modprobe tun
[ -c /dev/net/tun ] || fail 'The server has no /dev/net/tun.'"#
        )
    }

    /// Certificates and settings of OpenVPN.
    pub async fn settings(&self, gateway: &Gateway, server: &Signed, tls_crypt: &str) -> Result<(), String> {
        self.shell.step(&self.settings_script(gateway, server, tls_crypt)?, STEP_WITHIN).await
    }

    fn settings_script(&self, gateway: &Gateway, server: &Signed, tls_crypt: &str) -> Result<String, String> {
        let files = [("ca.crt", &gateway.ca_cert), ("server.crt", &server.cert), ("server.key", &server.key), ("tls-crypt.key", &tls_crypt.to_string())];
        let written: String = files.iter().map(|(name, text)| format!("cat > {FILES}/{name}.new <<'FILE_END' || exit 1\n{}\nFILE_END\n", text.trim_end())).collect();
        Ok(format!(
            r#"{}
umask 077
mkdir -p {FILES}/ccd || exit 1
{written}cat > {FILES}.conf.new <<'FILE_END' || exit 1
{}FILE_END
# Kept until the new ones have proven that they work.
if [ ! -d {BEFORE} ] && [ -s {FILES}/server.key ] && systemctl is-active --quiet {SERVICE}; then
  rm -rf {BEFORE}.new
  mkdir {BEFORE}.new && cp -p {FILES}/ca.crt {FILES}/server.crt {FILES}/server.key {FILES}/tls-crypt.key {FILES}.conf {BEFORE}.new/ && mv {BEFORE}.new {BEFORE} || fail 'The settings that work now could not be kept. Nothing was changed.'
fi
for f in ca.crt server.crt server.key tls-crypt.key; do mv {FILES}/$f.new {FILES}/$f || exit 1; done
mv {FILES}.conf.new {FILES}.conf || exit 1"#,
            self.owned(),
            config::server_conf(gateway)?
        ))
    }

    /// What devices may reach. It can change while the VPN runs.
    pub async fn firewall(&self, gateway: &Gateway) -> Result<(), String> {
        self.shell.step(&self.firewall_script(gateway)?, STEP_WITHIN).await
    }

    fn firewall_script(&self, gateway: &Gateway) -> Result<String, String> {
        let ufw = sync("ufw", &firewall::ufw_lines(gateway), r#"ufw show added | grep -qxF -- "ufw $line""#, "ufw $line </dev/null >/dev/null", UFW_REMOVE);
        let firewalld = sync(
            "firewalld",
            &firewall::firewalld_lines(gateway),
            r#"firewall-cmd --permanent $(printf %s "$line" | sed 's/--add/--query/') </dev/null >/dev/null 2>&1"#,
            "{ firewall-cmd --permanent $line </dev/null >/dev/null 2>&1 && firewall-cmd $line </dev/null >/dev/null 2>&1; }",
            FIREWALLD_REMOVE,
        );
        let forwarding = match gateway.routes.is_empty() {
            true => format!("rm -f {FORWARDING}"),
            false => format!("echo 'net.ipv4.ip_forward = 1' > {FORWARDING} && chmod 644 {FORWARDING} && sysctl -q -p {FORWARDING} || fail 'The server refused to pass on traffic (net.ipv4.ip_forward).'"),
        };
        Ok(format!(
            r#"{}
umask 077
cat > {FILES}/firewall.nft.new <<'FILE_END' || exit 1
{}FILE_END
nft -c -f {FILES}/firewall.nft.new || fail 'The firewall rules are not valid. Nothing was changed.'
mv {FILES}/firewall.nft.new {FILES}/firewall.nft || exit 1
cat > {FILES}/firewall.sh <<'FILE_END' || exit 1
{}FILE_END
umask 022
cat > /etc/systemd/system/{FIREWALL_SERVICE}.service <<'FILE_END' || exit 1
{}FILE_END
mkdir -p /etc/systemd/system/{SERVICE}.service.d
cat > /etc/systemd/system/{SERVICE}.service.d/deployment.conf <<'FILE_END' || exit 1
{}FILE_END
umask 077
systemctl daemon-reload
systemctl enable {FIREWALL_SERVICE} 2>/dev/null || exit 1
# A restart would take OpenVPN with it, and all connections. nft replaces the rules in one step.
systemctl reload-or-restart {FIREWALL_SERVICE} || {{ journalctl -u {FIREWALL_SERVICE} -n 5 --no-pager -o cat; fail 'The firewall rules could not be loaded.'; }}
{forwarding}
if command -v ufw >/dev/null && ufw status 2>/dev/null | grep -q '^Status: active'; then
  {ufw}
fi
if command -v firewall-cmd >/dev/null && firewall-cmd --state >/dev/null 2>&1; then
  {firewalld}
fi
exit 0"#,
            self.owned(),
            firewall::table(gateway)?,
            firewall::loader(gateway)?,
            firewall::unit(),
            firewall::before_openvpn(),
        ))
    }

    /// Starts the VPN, and looks whether it really works.
    pub async fn start(&self, gateway: &Gateway) -> Result<(), String> {
        self.shell.step(&self.start_script(gateway), STEP_WITHIN).await
    }

    /// A `start` that was repeated after a lost connection finds the earlier settings working, and
    /// would report the new ones as a success.
    pub async fn uses(&self, server: &Signed) -> Result<(), String> {
        let output = self.shell.root(&format!("cat {FILES}/server.crt"), &[], SHORT).await?;
        if output.status == "0" && output.text == server.cert.trim() { Ok(()) } else { Err("The new certificate was not taken. The gateway runs with the earlier one.".to_string()) }
    }

    fn start_script(&self, gateway: &Gateway) -> String {
        format!(
            r#"{}
systemctl enable {SERVICE} 2>/dev/null || exit 1
systemctl reset-failed {SERVICE} 2>/dev/null
why() {{ journalctl -u {SERVICE} -n 12 --no-pager -o cat | cut -c1-300; }}
works() {{
  timeout 60 systemctl restart {SERVICE} || {{ problem='OpenVPN did not start.'; return 1; }}
  problem='OpenVPN started, but it does not listen.'
  for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if systemctl is-active --quiet {SERVICE} && [ -S {SOCKET} ] && ip link show {TUNNEL} >/dev/null 2>&1 && ss -Hlun | awk '{{n=split($4,a,":"); print a[n]}}' | grep -qx {}; then return 0; fi
    sleep 1
  done
  return 1
}}
if works; then
  nft list table inet deployment_vpn >/dev/null 2>&1 || fail 'The firewall rules are not loaded.'
  rm -rf {BEFORE}
  exit 0
fi
why
first=$problem
if [ -d {BEFORE} ]; then
  cp -p {BEFORE}/*.crt {BEFORE}/*.key {FILES}/ && cp -p {BEFORE}/deployment.conf {FILES}.conf && systemctl reset-failed {SERVICE} 2>/dev/null
  works && rm -rf {BEFORE} && fail "$first The earlier settings are back, and the VPN runs with them."
fi
fail "$first""#,
            self.owned(),
            gateway.port
        )
    }

    /// Lets a device in, always with the same address.
    pub async fn let_in(&self, device: &Device) -> Result<(), String> {
        let output = self.shell.root(&self.let_in_script(device)?, &[], SHORT).await?;
        if output.status == "0" { Ok(()) } else { Err(format!("The gateway did not take the device: {}", output.text)) }
    }

    fn let_in_script(&self, device: &Device) -> Result<String, String> {
        let address = device.address.parse().map_err(|_| format!("{} is not an address", device.address))?;
        let file = shell_quote(&format!("{FILES}/ccd/{}", device.id));
        Ok(format!(
            "fail() {{ echo \"$1\"; exit 1; }}\n{}\numask 077; printf %s {} > {file}",
            self.owned(),
            shell_quote(&config::device_on_gateway(address))
        ))
    }

    /// Takes the device off the list first, so that it cannot come back, and then ends its
    /// connection. `Ok` only when OpenVPN says that it is gone.
    pub async fn shut_out(&self, device_id: &str) -> Result<(), String> {
        let output = self.shell.root(&self.shut_out_script(device_id), &[], SHORT).await?;
        if output.status == "0" { Ok(()) } else { Err(output.text) }
    }

    fn shut_out_script(&self, device_id: &str) -> String {
        let file = shell_quote(&format!("{FILES}/ccd/{device_id}"));
        format!(
            r#"fail() {{ echo "$1"; exit 1; }}
{}
rm -f {file}; [ ! -e {file} ] || fail 'The device could not be taken off the list.'
[ "$(systemctl show -p ActiveState --value {SERVICE})" != inactive ] || exit 0
answer=$({})
case $answer in *SUCCESS*|*'not found'*) ;; *) fail "OpenVPN did not confirm that the device is cut off. $answer";; esac"#,
            self.owned(),
            management(&format!("kill {device_id}"))
        )
    }

    /// Removes everything the app put on the server. The packages stay. A server that does not
    /// have this gateway is left alone.
    pub async fn remove(&self) -> Result<(), String> {
        self.shell.step(&self.remove_script(), STEP_WITHIN).await
    }

    fn remove_script(&self) -> String {
        format!(
            r#"[ -e {FOLDER}/owner ] || {{ rm -rf {FOLDER}; rmdir /var/lib/deployment-app 2>/dev/null; exit 0; }}
[ "$(cat {FOLDER}/owner)" = {} ] || exit 0
systemctl disable --now {SERVICE} {FIREWALL_SERVICE} >/dev/null 2>&1
if [ -s {FOLDER}/ufw ] && command -v ufw >/dev/null; then while read -r line; do {UFW_REMOVE}; done < {FOLDER}/ufw; fi
if [ -s {FOLDER}/firewalld ] && command -v firewall-cmd >/dev/null; then while read -r line; do {FIREWALLD_REMOVE}; done < {FOLDER}/firewalld; fi
command -v iptables >/dev/null && {{ {}; }}
nft delete table inet deployment_vpn 2>/dev/null
rm -rf {FILES} {FILES}.conf /etc/systemd/system/{SERVICE}.service.d /etc/systemd/system/{FIREWALL_SERVICE}.service {FORWARDING} {SOCKET} /run/openvpn-server/status-deployment.log
systemctl daemon-reload
systemctl reset-failed {SERVICE} {FIREWALL_SERVICE} 2>/dev/null
! systemctl is-active --quiet {SERVICE} && [ ! -e {FILES}.conf ] && [ ! -e {FILES} ] || fail 'The gateway could not be removed completely.'
rm -rf {FOLDER}
rmdir /var/lib/deployment-app 2>/dev/null
exit 0"#,
            shell_quote(&self.id),
            firewall::FORGET_FORWARDS
        )
    }

    pub(super) async fn ask(&self, script: &str) -> Result<Output, String> {
        self.shell.once(script, SHORT).await
    }

    pub(super) fn state_script(&self) -> String {
        format!(
            r#"[ "$(cat {FOLDER}/owner 2>/dev/null)" = {} ] || {{ echo gone=yes; exit 0; }}
export LC_ALL=C
systemctl is-active --quiet {SERVICE} && echo running=yes
systemctl is-enabled --quiet {SERVICE} 2>/dev/null && echo at_boot=yes
since=$(systemctl show -p ActiveEnterTimestamp --value {SERVICE}) && [ -n "$since" ] && echo "since=$(date -d "$since" +%s)"
nft list table inet deployment_vpn >/dev/null 2>&1 && echo rules=yes
{}
exit 0"#,
            shell_quote(&self.id),
            management("status 2")
        )
    }
}

/// Asks OpenVPN itself. Perl is a part of every Debian and Ubuntu, `socat` is not.
fn management(command: &str) -> String {
    format!(
        r#"perl -MIO::Socket::UNIX -e 'alarm 8; $s = IO::Socket::UNIX->new(Peer => "{SOCKET}") or exit 3; <$s>; print $s "$ARGV[0]\n"; while (<$s>) {{ next if /^>/; print; last if /^(END|SUCCESS|ERROR)/ }} print $s "quit\n"' {}"#,
        shell_quote(command)
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/gateway/remote.rs"]
mod tests;
