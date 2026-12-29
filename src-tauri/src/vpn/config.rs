//! Settings of OpenVPN, on the gateway and on a device.

use crate::vpn::model::Gateway;
use crate::vpn::pki::Signed;
use std::net::Ipv4Addr;

/// The service is `openvpn-server@deployment`, and this is the folder of its files.
pub const FILES: &str = "/etc/openvpn/server/deployment";
pub const SERVICE: &str = "openvpn-server@deployment";
pub const TUNNEL: &str = "tun-deploy";
/// Only root can enter the folder of the socket.
pub const SOCKET: &str = "/run/openvpn-server/deployment.sock";

pub fn server_conf(gateway: &Gateway) -> Result<String, String> {
    let subnet = gateway.net()?;
    let port = gateway.port;
    let routes: String = gateway.route_nets()?.iter().map(|route| format!("push \"route {} {}\"\n", route.address, route.mask())).collect();
    Ok(format!(
        "port {port}
proto udp
dev {TUNNEL}
dev-type tun
topology subnet
server {} 255.255.255.0
ca {FILES}/ca.crt
cert {FILES}/server.crt
key {FILES}/server.key
tls-crypt {FILES}/tls-crypt.key
dh none
tls-version-min 1.2
data-ciphers AES-256-GCM:CHACHA20-POLY1305
remote-cert-tls client
client-config-dir {FILES}/ccd
ccd-exclusive
keepalive 10 60
explicit-exit-notify 1
persist-key
persist-tun
management {SOCKET} unix
{routes}",
        subnet.address
    ))
}

/// The file of a device on the gateway. A device without one is refused.
pub fn device_on_gateway(address: Ipv4Addr) -> String {
    format!("ifconfig-push {address} 255.255.255.0\n")
}

/// The `.ovpn` file. It holds the private key of the device: whoever has it gets in.
pub fn profile(gateway: &Gateway, device: &Signed, tls_crypt: &str) -> String {
    let part = |name: &str, text: &str| format!("<{name}>\n{}\n</{name}>\n", text.trim_end());
    format!(
        "client
dev tun
proto udp
remote {} {}
resolv-retry infinite
nobind
persist-key
persist-tun
remote-cert-tls server
verify-x509-name server name
tls-version-min 1.2
data-ciphers AES-256-GCM:CHACHA20-POLY1305
verb 3
{}{}{}{}",
        gateway.endpoint,
        gateway.port,
        part("ca", &gateway.ca_cert),
        part("cert", &device.cert),
        part("key", &device.key),
        part("tls-crypt", tls_crypt),
    )
}

#[cfg(test)]
#[path = "../../tests/unit/vpn/config.rs"]
mod tests;
