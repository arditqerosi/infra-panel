use super::*;
use crate::cluster::setup::network::{Addresses, Blocked, Network, Port};
use std::collections::BTreeMap;

const GOOD: &str = "id=debian
system=Debian GNU/Linux 12 (bookworm)
arch=x86_64
systemd=yes
root=yes
cores=4
memory=8000000
disk=50000000
hostname=Node-1
containers=0
port=22
synchronised=yes
nft=yes
wireguard=yes
address=eth0 203.0.113.1/24
address=ens10 10.0.0.1/24
address=docker0 172.17.0.1/16
route=10.0.0.0/24 10.0.0.0/24 dev ens10";

fn titles(findings: &[Finding]) -> Vec<&str> {
    findings.iter().map(|f| f.title.as_str()).collect()
}

fn judged(text: &str, role: Role) -> Vec<Finding> {
    judge_server(&read_facts(text), role, "bob")
}

#[test]
fn reads_a_server() {
    let facts = read_facts(GOOD);
    assert_eq!(facts.hostname, "node-1");
    assert_eq!(facts.networks, [Net::parse("203.0.113.1/24").unwrap(), Net::parse("10.0.0.1/24").unwrap()]);
    assert_eq!((facts.memory, facts.listening.as_slice()), (8_000_000 * 1024, [22].as_slice()));
    assert_eq!(facts.firewall, None);
}

#[test]
fn a_good_server_has_no_findings() {
    assert!(judged(GOOD, Role::Control).is_empty());
}

#[test]
fn servers_are_only_added_to_a_cluster_whose_k3s_is_not_older() {
    let found = |version: &str| judge_member(&read_facts(&format!("{GOOD}\nk3s={version}")));
    assert_eq!(titles(&found("v1.35.5+k3s1")), ["Its k3s is too old to add servers"]);
    assert_eq!(found("v1.35.5+k3s1")[0].level, Level::Bad);
    for fine in [K3S_VERSION, "v1.36.1+k3s1", "v1.100.0+k3s1", ""] {
        assert!(found(fine).is_empty(), "{fine}");
    }
}

#[test]
fn an_empty_answer_never_passes() {
    assert!(judged("", Role::Worker).iter().any(|f| f.level == Level::Bad));
}

#[test]
fn says_what_stops_a_server() {
    for (from, to, title) in [
        ("id=debian", "id=fedora", "Not Debian or Ubuntu"),
        ("arch=x86_64", "arch=armv7l", "The processor is not supported"),
        ("systemd=yes\n", "", "No systemd"),
        ("root=yes\n", "", "No root"),
        ("cores=4", "cores=1", "Too small"),
        ("memory=8000000", "memory=1000000", "Too small"),
        ("disk=50000000", "disk=5000000", "Too little free disk space"),
        ("hostname=Node-1", "hostname=node_1", "The host name cannot be used"),
        ("containers=0", "kubernetes=k3s", "Kubernetes is already there"),
        ("port=22", "port=6443", "Something uses the ports of the cluster"),
        ("route=10.0.0.0/24", "route=10.42.8.0/24", "Its network overlaps the cluster's"),
    ] {
        let found = judged(&GOOD.replace(from, to), Role::Control);
        assert_eq!(titles(&found), [title], "{to}");
        assert_eq!(found[0].level, Level::Bad, "{to}");
    }
}

#[test]
fn a_small_server_can_still_be_a_worker() {
    let small = GOOD.replace("cores=4", "cores=1").replace("memory=8000000", "memory=1000000");
    assert!(judged(&small, Role::Worker).is_empty());
}

#[test]
fn a_container_or_a_web_server_only_warns() {
    let found = judged(&GOOD.replace("containers=0", "containers=2\nport=80"), Role::Control);
    assert_eq!(titles(&found), ["A web server is running", "Docker runs containers here"]);
    assert!(found.iter().all(|f| f.level == Level::Warning));
}

#[test]
fn a_missing_nft_or_time_synchronisation_only_warns() {
    let found = judged(&GOOD.replace("nft=yes\n", "").replace("synchronised=yes", "synchronised=no"), Role::Worker);
    assert_eq!(titles(&found), ["nftables will be installed", "The clock is not synchronised"]);
    assert!(found.iter().all(|f| f.level == Level::Warning));
}

#[test]
fn an_inactive_ufw_is_no_firewall() {
    assert_eq!(read_facts("ufw=Status: inactive").firewall, None);
    assert!(matches!(read_facts("ufw=Status: active\nufw=22/tcp ALLOW Anywhere").firewall, Some(Firewall::Ufw(_))));
    assert_eq!(read_facts("firewalld=10.0.0.2").firewall, Some(Firewall::Firewalld("10.0.0.2".into())));
}

fn candidates(names: &[&'static str]) -> Vec<Candidate<'static>> {
    names.iter().map(|name| Candidate { name, role: Role::Control, facts: Facts { hostname: name.to_string(), wireguard: true, ..Facts::default() } }).collect()
}

fn quiet() -> Network {
    Network { kind: Kind::Private, unreachable: vec![], blocked: vec![], slowest: Some(1.0), slowest_control: Some(1.0) }
}

fn places(count: u8) -> Vec<Addresses> {
    (1..=count).map(|i| Addresses { private: Some([10, 0, 0, i].into()), public: None }).collect()
}

#[test]
fn servers_with_the_same_host_name_are_named() {
    let mut servers = candidates(&["a", "b", "c"]);
    servers[2].facts.hostname = "a".into();
    let (each, _) = judge_together(&servers, &places(3), &quiet());
    assert_eq!((titles(&each[0]), each[1].len()), (vec!["The host name is not unique"], 0));
    assert!(each[0][0].detail.contains("like c."));
}

#[test]
fn closed_tcp_stops_and_silent_udp_warns() {
    let servers = candidates(&["a", "b", "c"]);
    let blocked = |port| Network { blocked: vec![Blocked { to: 0, ports: BTreeMap::from([(port, vec![1, 2])]) }], ..quiet() };
    let (tcp, _) = judge_together(&servers, &places(3), &blocked(Port::Tcp(6443)));
    assert_eq!((tcp[0][0].level, tcp[0][0].items.as_slice()), (Level::Bad, ["TCP 6443, from b and c".to_string()].as_slice()));
    let (udp, _) = judge_together(&servers, &places(3), &blocked(Port::Udp(8472)));
    assert_eq!(udp[0][0].level, Level::Warning);
}

#[test]
fn its_own_firewall_is_named_instead_of_the_provider() {
    let mut servers = candidates(&["a", "b"]);
    servers[0].facts.firewall = Some(Firewall::Ufw("Status: active".into()));
    let network = Network { blocked: vec![Blocked { to: 0, ports: BTreeMap::from([(Port::Tcp(6443), vec![1])]) }], ..quiet() };
    let (each, _) = judge_together(&servers, &places(2), &network);
    assert_eq!(titles(&each[0]), ["The firewall needs rules for the cluster"]);
}

#[test]
fn clocks_and_distance_are_about_all_servers() {
    let mut servers = candidates(&["a", "b"]);
    servers[0].facts.ahead = -20.0;
    let (_, all) = judge_together(&servers, &places(2), &Network { slowest_control: Some(40.0), ..quiet() });
    assert_eq!(titles(&all), ["The clocks differ", "The control servers are far apart"]);
}

#[test]
fn only_an_odd_number_of_control_servers_is_accepted() {
    let choose = |roles: &[Role]| -> Vec<ChosenServer> {
        roles.iter().enumerate().map(|(i, role)| ChosenServer { server_id: i.to_string(), role: *role }).collect()
    };
    assert!(check_choice(&choose(&[Role::Control])).is_ok());
    assert!(check_choice(&choose(&[Role::Control, Role::Control])).is_err());
    assert!(check_choice(&choose(&[Role::Worker])).is_err());
    let mut twice = choose(&[Role::Control, Role::Worker]);
    twice[1].server_id = "0".into();
    assert!(check_choice(&twice).is_err());
}

#[tokio::test]
#[ignore = "needs throwaway machines: CHECK_KEY is a private key file, CHECK_SERVERS name=host:port,…"]
async fn live_52_checks_throwaway_machines() {
    let Ok(key) = std::env::var("CHECK_KEY") else { return println!("skipped: CHECK_KEY is not set") };
    let key = std::fs::read_to_string(key).unwrap();
    let encoded = service::encode_ssh_key(&key, None).unwrap();
    let mut chosen = Vec::new();
    for (i, entry) in std::env::var("CHECK_SERVERS").unwrap().split(',').enumerate() {
        let (name, place) = entry.split_once('=').unwrap();
        let (host, port) = place.split_once(':').unwrap();
        let server = Server {
            id: format!("check-{name}"),
            name: name.into(),
            host: host.into(),
            port: port.parse().unwrap(),
            username: std::env::var("CHECK_USER").unwrap_or("root".into()),
            auth_type: "key".into(),
            ssh_key_encrypted: Some(encoded.clone()),
            password_encrypted: None,
            monitored: false,
            jump_server_id: None,
            created_at: String::new(),
        };
        chosen.push((server, if i < 3 { Role::Control } else { Role::Worker }));
    }
    println!("{}", serde_json::to_string_pretty(&check(chosen).await).unwrap());
}
