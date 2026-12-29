use super::*;

const GOOD: &str = "id=debian\nsystem=Debian GNU/Linux 12\nsystemd=yes\nroot=yes\ntunnel=yes\nudp=53\naddress=203.0.113.24/24\naddress=172.17.0.1/16\nroute=203.0.113.0/24\nfirewall=ufw\n";

fn server() -> Server {
    Server {
        id: "s1".into(),
        name: "web-01".into(),
        host: "203.0.113.24".into(),
        port: 22,
        username: "deploy".into(),
        auth_type: "key".into(),
        ssh_key_encrypted: None,
        password_encrypted: None,
        monitored: true,
        jump_server_id: None,
        created_at: String::new(),
    }
}

fn plan() -> Plan {
    Plan { endpoint: "203.0.113.24".into(), port: 1194, subnet: None, routes: vec![] }
}

fn net(text: &str) -> Net {
    Net::parse(text).unwrap()
}

fn bad(check: &GatewayCheck) -> Vec<&str> {
    check.findings.iter().filter(|f| f.level == Level::Bad).map(|f| f.title.as_str()).collect()
}

#[test]
fn a_good_server_is_ready() {
    let check = judge(&read_facts(GOOD), &plan(), &server(), &[]);
    assert!(check.ready, "{:?}", check.findings);
    assert_eq!(check.subnet.as_deref(), Some("10.8.0.0/24"));
    assert!(check.findings.iter().any(|f| f.detail.contains("ufw is on")));
    // What the server cannot see is said every time.
    assert!(check.findings.iter().any(|f| f.level == Level::Warning && f.title.contains("provider")));
}

#[test]
fn each_problem_stops_it() {
    for (from, to, title) in [
        ("id=debian", "id=fedora", "System"),
        ("systemd=yes\n", "", "System"),
        ("root=yes\n", "", "Rights"),
        ("tunnel=yes\n", "", "Tunnel device"),
        ("udp=53", "udp=1194", "The port is in use"),
        ("udp=53", "other=/etc/openvpn/server/office.conf", "An OpenVPN is already set up"),
    ] {
        let check = judge(&read_facts(&GOOD.replace(from, to)), &plan(), &server(), &[]);
        assert!(!check.ready && bad(&check) == [title], "{title}: {:?}", check.findings);
        assert_eq!(check.findings[0].level, Level::Bad, "the worst comes first");
    }
}

#[test]
fn without_root_nothing_is_claimed_about_another_vpn() {
    let check = judge(&read_facts(&GOOD.replace("root=yes\n", "")), &plan(), &server(), &[]);
    assert!(!check.findings.iter().any(|f| f.title == "Another VPN"));
}

#[test]
fn the_range_for_devices_meets_no_other() {
    let facts = read_facts(&format!("{GOOD}address=10.8.0.5/16\n"));
    let mut wanted = plan();
    let free = judge(&facts, &wanted, &server(), &[net("10.19.0.0/24")]).subnet.unwrap();
    assert_eq!(free, "10.30.0.0/24");
    wanted.subnet = Some(net("10.8.3.0/24"));
    assert_eq!(bad(&judge(&facts, &wanted, &server(), &[])), ["The range for the devices is in use"]);
    // Pods of a cluster.
    wanted.subnet = Some(net("10.42.7.0/24"));
    assert!(!judge(&facts, &wanted, &server(), &[]).ready);
    let ten = free_subnet(&[net("10.0.0.0/8")]).unwrap();
    assert_eq!(ten.to_string(), "172.20.200.0/24");
}

#[test]
fn a_private_network_that_the_server_is_not_in() {
    let mut wanted = plan();
    wanted.routes = vec![net("10.0.0.0/24")];
    let warned = |facts: &Facts| judge(facts, &wanted, &server(), &[]).findings.iter().any(|f| f.title == "Private network" && f.level == Level::Warning);
    assert!(warned(&read_facts(GOOD)));
    assert!(!warned(&read_facts(&format!("{GOOD}address=10.0.0.7/24\n"))));
}

#[test]
fn ssh_that_would_go_through_the_vpn() {
    let mut wanted = plan();
    wanted.routes = vec![net("10.0.0.0/24")];
    let warned = |server: &Server| judge(&read_facts(GOOD), &wanted, server, &[]).findings.iter().any(|f| f.title == "SSH through the VPN");
    assert!(!warned(&server()));
    let inside = Server { host: "10.0.0.7".into(), ..server() };
    assert!(warned(&inside));
    assert!(!warned(&Server { jump_server_id: Some("s2".into()), ..inside }));
}

#[cfg(unix)]
#[test]
fn the_script_is_valid() {
    let output = std::process::Command::new("sh").args(["-n", "-c", &facts_command()]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}
