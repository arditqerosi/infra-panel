use super::*;
use crate::vpn::model::tests::gateway;

#[test]
fn only_listed_devices_get_in() {
    let text = server_conf(&Gateway { port: 443, ..gateway() }).unwrap();
    for line in ["port 443", "server 10.8.0.0 255.255.255.0", "ccd-exclusive", "remote-cert-tls client", "tls-crypt /etc/openvpn/server/deployment/tls-crypt.key", "tls-version-min 1.2"] {
        assert!(text.lines().any(|l| l == line), "{line}\n{text}");
    }
    assert!(!text.contains("client-to-client") && !text.contains("redirect-gateway"));
}

#[test]
fn devices_learn_the_way_to_private_networks() {
    let text = server_conf(&Gateway { routes: vec!["10.0.0.0/20".into()], ..gateway() }).unwrap();
    assert!(text.contains("push \"route 10.0.0.0 255.255.240.0\"\n"), "{text}");
}

#[test]
fn the_file_of_a_device_has_everything_in_it() {
    let device = Signed { cert: "CERT\n".into(), key: "KEY\n".into(), ends: String::new() };
    let text = profile(&gateway(), &device, "TLS\n");
    for part in ["remote vpn.example.com 1194\n", "<ca>\nCA\n</ca>\n", "<cert>\nCERT\n</cert>\n", "<key>\nKEY\n</key>\n", "<tls-crypt>\nTLS\n</tls-crypt>\n", "verify-x509-name server name"] {
        assert!(text.contains(part), "{part}");
    }
}
