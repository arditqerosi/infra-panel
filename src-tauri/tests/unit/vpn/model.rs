use super::*;

pub fn gateway() -> Gateway {
    Gateway {
        id: "7d1c".into(),
        server_id: "s1".into(),
        name: "web-01".into(),
        endpoint: "vpn.example.com".into(),
        port: 1194,
        subnet: "10.8.0.0/24".into(),
        routes: vec![],
        open_ports: vec![],
        status: GatewayStatus::Ready,
        message: None,
        ca_cert: "CA\n".into(),
        server_cert_expires_at: None,
        created_at: "2026-12-29T00:00:00Z".into(),
    }
}

pub fn device() -> Device {
    Device {
        id: "d1".into(),
        gateway_id: "7d1c".into(),
        name: "Work laptop".into(),
        address: "10.8.0.2".into(),
        expires_at: "2027-12-29T00:00:00Z".into(),
        removing: false,
        created_at: "2026-12-29T00:00:00Z".into(),
    }
}

fn wanted(endpoint: &str, subnet: &str, routes: &[&str]) -> Result<Plan, String> {
    WantedGateway { server_id: "s1".into(), endpoint: endpoint.into(), port: 1194, subnet: subnet.into(), routes: routes.iter().map(|r| r.to_string()).collect() }.read()
}

#[test]
fn reads_what_the_person_wants() {
    let plan = wanted(" vpn.example.com ", "10.8.0.7/24", &["10.0.0.5/24", "", "10.0.0.0/24"]).unwrap();
    assert_eq!(plan.endpoint, "vpn.example.com");
    assert_eq!(plan.subnet.unwrap().to_string(), "10.8.0.0/24");
    assert_eq!(plan.routes.iter().map(Net::to_string).collect::<Vec<_>>(), ["10.0.0.0/24"]);
    assert_eq!(wanted("203.0.113.24", "", &[]).unwrap().subnet, None);
}

#[test]
fn refuses_what_cannot_work() {
    for endpoint in ["", "a b", "a\nremote evil", "x;y"] {
        assert!(wanted(endpoint, "", &[]).is_err(), "{endpoint:?}");
    }
    for subnet in ["10.8.0.0/16", "8.8.8.0/24", "nonsense"] {
        assert!(wanted("a", subnet, &[]).is_err(), "{subnet}");
    }
    // All of the internet, or an address of somebody else, must not go through the VPN.
    for route in ["0.0.0.0/0", "8.8.8.8", "10.0.0.0/4"] {
        assert!(wanted("a", "", &[route]).is_err(), "{route}");
    }
    assert!(wanted("10.0.0.7", "", &["10.0.0.0/24"]).unwrap_err().contains("behind the VPN"));
    assert!(wanted("a", "10.8.0.0/24", &["10.0.0.0/8"]).unwrap_err().contains("overlaps"));
}

#[test]
fn the_gateway_has_the_first_address() {
    assert_eq!(gateway().address().unwrap().to_string(), "10.8.0.1");
}
