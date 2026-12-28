use super::*;

fn nets(text: &[&str]) -> Vec<Net> {
    text.iter().map(|t| Net::parse(t).unwrap()).collect()
}

fn ip(text: &str) -> Ipv4Addr {
    text.parse().unwrap()
}

/// Every server reaches every address of the others on every port.
fn all_open(addresses: &[Addresses]) -> Probes {
    let mut probes = Probes::new();
    for from in 0..addresses.len() {
        for (to, its) in addresses.iter().enumerate().filter(|(to, _)| *to != from) {
            for address in its.all() {
                let tcp = CLUSTER_PORTS.map(Port::Tcp).into_iter().chain([Port::Tcp(22)]);
                let answered = tcp.chain([Port::Udp(8472), Port::Udp(51820)]).collect();
                probes.insert((from, address), Probe { milliseconds: Some(1.0 + to as f64), answered });
            }
        }
    }
    probes
}

#[test]
fn a_network_contains_what_lies_in_it() {
    assert!(PODS.contains(&Net::parse("10.42.3.0/24").unwrap()));
    assert!(!PODS.contains(&Net::parse("10.0.0.0/8").unwrap()));
    assert!(Net::parse("0.0.0.0/0").unwrap().contains(&PODS));
    assert_eq!(Net::parse("10.0.0.1/33"), None);
}

#[test]
fn the_private_address_is_the_one_in_the_shared_network() {
    let found = addresses(&[
        nets(&["203.0.113.1/24", "172.20.0.1/16", "10.0.0.1/24"]),
        nets(&["203.0.113.2/24", "10.0.0.2/24"]),
        nets(&["10.0.0.3/24"]),
    ]);
    assert_eq!(found[0], Addresses { private: Some(ip("10.0.0.1")), public: Some(ip("203.0.113.1")) });
    assert_eq!(found[2], Addresses { private: Some(ip("10.0.0.3")), public: None });
}

#[test]
fn takes_the_private_network_when_everybody_is_in_it() {
    let its = addresses(&[nets(&["10.0.0.1/24", "203.0.113.1/24"]), nets(&["10.0.0.2/24", "203.0.113.2/24"])]);
    let network = judge(&[Role::Control, Role::Worker], &its, &all_open(&its));
    assert_eq!((network.kind, network.unreachable.len(), network.blocked.len()), (Kind::Private, 0, 0));
    assert_eq!((network.slowest, network.slowest_control), (Some(2.0), None));
}

#[test]
fn falls_back_to_the_public_addresses() {
    let its = addresses(&[nets(&["10.0.0.1/24", "203.0.113.1/24"]), nets(&["203.0.113.2/24"])]);
    let network = judge(&[Role::Control, Role::Worker], &its, &all_open(&its));
    assert_eq!((network.kind, network.unreachable.len()), (Kind::Public, 0));
}

#[test]
fn an_address_two_servers_share_reaches_neither() {
    let its = addresses(&[nets(&["10.0.0.1/24"]), nets(&["10.0.0.1/24"])]);
    let network = judge(&[Role::Control, Role::Worker], &its, &all_open(&its));
    assert_eq!(network.unreachable.len(), 2);
}

#[test]
fn a_closed_port_counts_only_where_it_is_needed() {
    let its = addresses(&[nets(&["10.0.0.1/24"]), nets(&["10.0.0.2/24"]), nets(&["10.0.0.3/24"])]);
    let mut probes = all_open(&its);
    for probe in probes.values_mut() {
        probe.answered.remove(&Port::Tcp(2380));
    }
    let one_control = judge(&[Role::Control, Role::Worker, Role::Worker], &its, &probes);
    assert!(one_control.blocked.is_empty());
    let two = judge(&[Role::Control, Role::Control, Role::Worker], &its, &probes);
    assert_eq!(two.blocked[0], Blocked { to: 0, ports: BTreeMap::from([(Port::Tcp(2380), vec![1])]) });
}

#[test]
fn reads_what_the_servers_found_out() {
    let mut probes = Probes::new();
    read_probes(0, "ping 10.0.0.2 0.512\ntcp 10.0.0.2 6443\nudp 10.0.0.2 8472\nnonsense\n", &mut probes);
    let probe = &probes[&(0, ip("10.0.0.2"))];
    assert_eq!(probe.milliseconds, Some(0.512));
    assert_eq!(probe.answered, HashSet::from([Port::Tcp(6443), Port::Udp(8472)]));
}
