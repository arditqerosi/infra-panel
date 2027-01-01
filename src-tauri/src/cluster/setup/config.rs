//! What is written on the servers of a new cluster: the settings of k3s and the firewall table.
//! Pure functions, so that what the person is shown is what is written.

use crate::cluster::setup::network::{Kind, Role, CLUSTER_PORTS};
use std::net::Ipv4Addr;

pub const K3S_VERSION: &str = "v1.36.8+k3s1";
pub const K3S_AMD64: &str = "6f549a6b19f92a3626de9490ac63ae5286504e42de05aca58de85a7d95ac0ae8";
pub const K3S_ARM64: &str = "dff6dde891bb7f08b23b78380e000514688c02253843a3790e3ea917ddb1c233";
pub const INSTALLER: &str = include_str!("k3s/install.sh");
/// Its members may read the kubeconfig on the control servers.
pub const GROUP: &str = "k3s-admin";
pub const KUBECONFIG: &str = "/etc/rancher/k3s/k3s.yaml";
/// Stands in the preview for what is only known on the server, or secret.
pub const HIDDEN_TOKEN: &str = "<the key to join, from the keychain>";

/// `/etc/rancher/k3s/config.yaml`. `controls`: the addresses of the control servers, the first one
/// first. What must be the same on all control servers comes from here only.
pub fn k3s_config(role: Role, address: Ipv4Addr, controls: &[Ipv4Addr], network: Kind, token: &str) -> String {
    let mut lines = vec![format!("token: \"{token}\""), format!("node-ip: {address}")];
    match controls.first() {
        Some(first) if *first != address => lines.push(format!("server: https://{first}:6443")),
        _ => lines.push("cluster-init: true".to_string()),
    }
    if role == Role::Control {
        let names: Vec<String> = controls.iter().map(Ipv4Addr::to_string).collect();
        lines.push(format!("tls-san: [{}]", names.join(", ")));
        lines.push("secrets-encryption: true".to_string());
        lines.push("write-kubeconfig-mode: \"0640\"".to_string());
        lines.push(format!("write-kubeconfig-group: {GROUP}"));
        if network == Kind::Public {
            lines.push("flannel-backend: wireguard-native".to_string());
        }
    }
    lines.join("\n") + "\n"
}

/// Drops the ports of the cluster for everybody but its servers, and accepts all else: it cannot
/// close SSH. The first two lines replace the table when it is loaded again.
pub fn firewall_table(nodes: &[Ipv4Addr]) -> String {
    let nodes: Vec<String> = nodes.iter().map(Ipv4Addr::to_string).collect();
    let tcp = CLUSTER_PORTS.map(|port| port.to_string()).join(", ");
    let udp = [Kind::Private, Kind::Public].map(|kind| kind.pod_port().to_string()).join(", ");
    format!(
        r#"table inet deployment_cluster
delete table inet deployment_cluster
table inet deployment_cluster {{
  set nodes {{ type ipv4_addr; elements = {{ {} }} }}
  chain input {{
    type filter hook input priority filter - 10; policy accept;
    iifname {{ "lo", "cni0", "flannel.1", "flannel-wg" }} accept
    ip saddr @nodes accept
    tcp dport {{ {tcp} }} drop
    udp dport {{ {udp} }} drop
  }}
}}
"#,
        nodes.join(", ")
    )
}

/// After the firewall of the system, which empties all tables when it starts.
pub const FIREWALL_UNIT: &str = "[Unit]
Description=Ports of the cluster, for its servers only
After=nftables.service
Before=k3s.service k3s-agent.service
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/sbin/nft -f /etc/deployment-app/cluster.nft
[Install]
WantedBy=multi-user.target
";

#[cfg(test)]
#[path = "../../../tests/unit/cluster/setup/config.rs"]
mod tests;
