//! What to put into the project, for each proxy. The proxy must keep it with the next deploy, so
//! it belongs into the repository and not onto the server.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Proxy {
    Nginx,
    Traefik,
    Caddy,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lines {
    pub proxy: Proxy,
    pub place: &'static str,
    pub text: String,
    pub note: &'static str,
}

/// `range`: the addresses of the devices.
pub fn lines(domain: &str, range: &str) -> Vec<Lines> {
    vec![
        Lines {
            proxy: Proxy::Nginx,
            place: "In every server block of this domain, also the one for port 80",
            text: format!("server_name {domain};\nallow {range};   # devices on the VPN\ndeny  all;            # everybody else gets 403\n"),
            note: "A return or rewrite answers before nginx asks this rule, also inside a location. Let the app test the paths that have one. A location with an allow or deny of its own ignores these lines, so add them there too, and satisfy any lets a password in without the VPN. If the file is mounted on its own, restart nginx: after a reload the container still has the old one.",
        },
        Lines {
            proxy: Proxy::Traefik,
            place: "In the labels of the service, in the Compose file",
            text: format!("- \"traefik.http.middlewares.vpn-only.ipallowlist.sourcerange={range}\"\n- \"traefik.http.routers.ROUTER.middlewares=vpn-only\"\n"),
            note: "Write the name of your router instead of ROUTER, and do it for each router of this domain. If it has middlewares already, put vpn-only first. Traefik 2 calls it ipwhitelist.",
        },
        Lines {
            proxy: Proxy::Caddy,
            place: "In the Caddyfile, in the block of this domain",
            // `route` keeps the order: on its own, Caddy asks `handle` and `redir` before `respond`.
            text: format!("{domain} {{\n    @outside not remote_ip {range}\n    route {{\n        respond @outside 403\n        handle {{\n            # your other lines go in here\n        }}\n    }}\n}}\n"),
            note: "Lines such as tls and log stay outside of route. A redir, handle or reverse_proxy outside of it can answer everybody before the rule is asked.",
        },
    ]
}

#[cfg(test)]
#[path = "../../../tests/unit/vpn/domain/lines.rs"]
mod tests;
