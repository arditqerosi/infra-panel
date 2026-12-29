use super::*;
use crate::vpn::model::tests::gateway;

#[test]
fn a_device_reaches_only_websites() {
    let text = table(&gateway()).unwrap();
    assert!(text.contains("ip daddr 10.8.0.1 tcp dport { 80,443 } accept\n    counter drop"), "{text}");
    assert!(!text.contains("masquerade"));
    assert!(!loader(&gateway()).unwrap().contains("iptables"));
}

#[test]
fn ports_and_networks_that_were_added() {
    let gateway = Gateway { open_ports: vec![5432, 80], routes: vec!["10.0.0.0/24".into(), "192.168.4.0/24".into()], ..gateway() };
    let text = table(&gateway).unwrap();
    assert!(text.contains("dport { 80,443,5432 }"), "{text}");
    let of_the_server = text.find("fib daddr type local drop").unwrap();
    assert!(of_the_server < text.find("ip daddr { 10.0.0.0/24, 192.168.4.0/24 } accept").unwrap());
    assert!(text.contains("ip saddr 10.8.0.0/24 ip daddr { 10.0.0.0/24, 192.168.4.0/24 } masquerade"));
    let loader = loader(&gateway).unwrap();
    assert_eq!(loader.matches("-I FORWARD").count(), 4);
    assert!(loader.find("nft -f").unwrap() < loader.find("iptables").unwrap());
}

#[test]
fn lines_for_other_firewalls() {
    assert_eq!(ufw_lines(&gateway()), ["allow 1194/udp", "allow in on tun-deploy to any port 80,443 proto tcp"]);
    assert_eq!(firewalld_lines(&gateway())[0], "--add-port=1194/udp");
}
