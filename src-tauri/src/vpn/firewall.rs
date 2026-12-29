//! What a device may reach. Our own nftables table only drops, so it cannot open what another
//! firewall closes. The lines for `ufw` and `firewalld` let the VPN through theirs.

use crate::vpn::config::{FILES, TUNNEL};
use crate::vpn::model::Gateway;

/// For the websites. They are always open to devices.
const WEB: [u16; 2] = [80, 443];
/// `ufw` takes at most 15 ports in one rule.
pub const MOST_OPEN_PORTS: usize = 15 - WEB.len();

fn ports(gateway: &Gateway) -> String {
    let mut ports: Vec<u16> = WEB.iter().chain(&gateway.open_ports).copied().collect();
    ports.sort_unstable();
    ports.dedup();
    ports.iter().map(u16::to_string).collect::<Vec<_>>().join(",")
}

/// The chain comes before Docker rewrites the port, so one rule covers the server and its
/// containers. The first two lines replace the table when it is loaded again.
pub fn table(gateway: &Gateway) -> Result<String, String> {
    let (address, subnet) = (gateway.address()?, gateway.net()?);
    let routes = gateway.route_nets()?.iter().map(|route| route.to_string()).collect::<Vec<_>>().join(", ");
    let (mut to_routes, mut hide) = (String::new(), String::new());
    if !routes.is_empty() {
        // The server has an address in there too, which would lead around the list of ports.
        to_routes = format!("    fib daddr type local tcp dport {{ {} }} accept\n    fib daddr type local drop\n    ip daddr {{ {routes} }} accept\n", ports(gateway));
        // The machines there have no way back to the addresses of the devices.
        hide = format!(
            "  chain to_routes {{
    type nat hook postrouting priority 100; policy accept;
    ip saddr {subnet} ip daddr {{ {routes} }} masquerade
  }}
"
        );
    }
    Ok(format!(
        "table inet deployment_vpn
delete table inet deployment_vpn
table inet deployment_vpn {{
  chain from_vpn {{
    type filter hook prerouting priority -150; policy accept;
    iifname != \"{TUNNEL}\" accept
    ct state established,related accept
    ip saddr != {subnet} drop
    ip daddr {address} icmp type echo-request accept
    ip daddr {address} tcp dport {{ {} }} accept
{to_routes}    counter drop
  }}
{hide}}}
",
        ports(gateway)
    ))
}

/// Loads the table. Docker and ufw refuse to pass on what is not theirs, so the private networks
/// also need a line in the chain that all of them use.
pub fn loader(gateway: &Gateway) -> Result<String, String> {
    let mut script = format!("#!/bin/sh\n/usr/sbin/nft -f {FILES}/firewall.nft || exit 1\n");
    let routes = gateway.route_nets()?;
    if !routes.is_empty() {
        script.push_str(&format!("command -v iptables >/dev/null || exit 0\n{FORGET_FORWARDS}\n"));
        for route in routes {
            script.push_str(&format!(
                "iptables -w 10 -I FORWARD -i {TUNNEL} -d {route} -j ACCEPT || exit 1\niptables -w 10 -I FORWARD -o {TUNNEL} -s {route} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT || exit 1\n"
            ));
        }
    }
    Ok(script)
}

pub const FORGET_FORWARDS: &str =
    "iptables -w 10 -S FORWARD 2>/dev/null | grep -- ' tun-deploy ' | sed 's/^-A/-D/' | while read -r rule; do iptables -w 10 $rule </dev/null; done";

/// `ufw <line>` adds it, `ufw delete <line>` takes it away.
pub fn ufw_lines(gateway: &Gateway) -> Vec<String> {
    vec![format!("allow {}/udp", gateway.port), format!("allow in on {TUNNEL} to any port {} proto tcp", ports(gateway))]
}

/// `firewall-cmd <line>`, where `--add` becomes `--remove` to take it away. What comes out of the
/// tunnel is limited by our own table.
pub fn firewalld_lines(gateway: &Gateway) -> Vec<String> {
    vec![format!("--add-port={}/udp", gateway.port), format!("--zone=trusted --add-interface={TUNNEL}")]
}

/// nftables empties all rules when it is restarted, reloaded or stopped. This unit goes with it.
pub fn unit() -> String {
    format!(
        "[Unit]
Description=Limits what VPN devices reach
After=nftables.service ufw.service firewalld.service
PartOf=nftables.service
ReloadPropagatedFrom=nftables.service
Before=openvpn-server@deployment.service
# Changing ports several times in a row is allowed.
StartLimitIntervalSec=0
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/bin/sh {FILES}/firewall.sh
ExecReload=/bin/sh {FILES}/firewall.sh
[Install]
WantedBy=multi-user.target
"
    )
}

/// OpenVPN neither starts nor stays without the rules: devices would reach every port.
pub fn before_openvpn() -> String {
    format!("[Unit]\nBindsTo=deployment-vpn-firewall.service\nAfter=deployment-vpn-firewall.service\n[Service]\nExecStartPre=+/bin/sh {FILES}/firewall.sh\n")
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/firewall.rs"]
mod tests;
