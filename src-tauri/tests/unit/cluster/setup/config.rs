use super::*;

const A: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const B: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);

#[test]
fn the_first_server_makes_the_cluster_and_the_others_join_it() {
    let first = k3s_config(Role::Control, A, &[A, B], Kind::Private, "t0k");
    assert!(first.contains("cluster-init: true\n") && !first.contains("server:"));
    let second = k3s_config(Role::Control, B, &[A, B], Kind::Private, "t0k");
    assert!(second.contains("server: https://10.0.0.1:6443\n") && !second.contains("cluster-init"));
}

#[test]
fn control_servers_get_equal_settings_and_workers_none_of_them() {
    let settings = |text: String| text.lines().skip(3).map(str::to_string).collect::<Vec<_>>();
    let first = settings(k3s_config(Role::Control, A, &[A, B], Kind::Public, "t"));
    assert_eq!(first, settings(k3s_config(Role::Control, B, &[A, B], Kind::Public, "t")));
    assert!(first.contains(&"flannel-backend: wireguard-native".to_string()) && first.contains(&"secrets-encryption: true".to_string()));
    let worker = k3s_config(Role::Worker, B, &[A], Kind::Public, "t");
    assert_eq!(worker, "token: \"t\"\nnode-ip: 10.0.0.2\nserver: https://10.0.0.1:6443\n");
}

#[test]
fn the_table_only_drops_the_ports_of_the_cluster() {
    let table = firewall_table(&[A, B]);
    assert!(table.contains("elements = { 10.0.0.1, 10.0.0.2 }") && table.contains("policy accept"));
    let drops: Vec<&str> = table.lines().map(str::trim).filter(|l| l.ends_with("drop")).collect();
    assert_eq!(drops, ["tcp dport { 6443, 2379, 2380, 10250 } drop", "udp dport { 8472, 51820 } drop"]);
}
