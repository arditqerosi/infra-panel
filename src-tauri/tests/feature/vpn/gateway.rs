//! Installs and removes a gateway for real, so only on throwaway machines with systemd that have
//! no OpenVPN of their own. Ignored by default, and skipped without:
//!
//! - PANEL_TEST_VPN_KEY: a private key for root on them
//! - PANEL_TEST_VPN_HOST: the address of the machine
//! - PANEL_TEST_VPN_ROUTE (optional): a private network that it is in

use crate::net::Net;
use crate::server::model::Server;
use crate::server::service;
use crate::vpn::gateway::check::check;
use crate::vpn::gateway::install::{put, Keys};
use crate::vpn::gateway::remote::Remote;
use crate::vpn::gateway::state::state;
use crate::vpn::model::{Device, Gateway, GatewayStatus, Plan};
use crate::vpn::{config, devices, pki, repository};

pub fn server() -> Option<Server> {
    let (Ok(key), Ok(host)) = (std::env::var("PANEL_TEST_VPN_KEY"), std::env::var("PANEL_TEST_VPN_HOST")) else {
        println!("PANEL_TEST_VPN_* not set: skipped");
        return None;
    };
    Some(Server {
        id: format!("vpn-{host}"),
        name: "throwaway".into(),
        host,
        port: 22,
        username: "root".into(),
        auth_type: "key".into(),
        ssh_key_encrypted: Some(std::fs::read(key).unwrap()),
        password_encrypted: None,
        monitored: false,
        jump_server_id: None,
        created_at: String::new(),
    })
}

pub async fn sh(server: &Server, script: &str) -> String {
    let session = service::ssh_session_long_lived(server).await.unwrap();
    let output = tokio::time::timeout(std::time::Duration::from_secs(40), session.execute_full(script)).await.expect(script).unwrap();
    output.stdout.trim().to_string()
}

/// Everything a gateway could leave behind.
const TRACES: &str = "ls -d /etc/openvpn/server/deployment* /etc/systemd/system/*deployment* /var/lib/deployment-app/vpn /etc/sysctl.d/60-deployment* /run/openvpn-server/*deployment* 2>/dev/null; nft list tables | grep deployment_vpn; ip -br link | grep tun-deploy; iptables -S 2>/dev/null | grep tun-deploy; ufw show added 2>/dev/null | grep -e 1194 -e tun-deploy; firewall-cmd --list-all-zones 2>/dev/null | grep -e 1194 -e tun-deploy; true";

fn new_gateway(server: &Server, subnet: &str, route: Option<String>) -> (Gateway, Keys) {
    let ca = pki::new_ca().unwrap();
    let keys = Keys { ca_key: ca.key, tls_crypt: pki::new_tls_crypt().unwrap() };
    let gateway = Gateway {
        id: uuid::Uuid::new_v4().to_string(),
        server_id: server.id.clone(),
        name: server.name.clone(),
        endpoint: server.host.clone(),
        port: 1194,
        subnet: subnet.to_string(),
        routes: route.into_iter().collect(),
        open_ports: vec![],
        status: GatewayStatus::Installing,
        message: None,
        ca_cert: ca.cert,
        server_cert_expires_at: None,
        created_at: String::new(),
    };
    (gateway, keys)
}

#[tokio::test]
#[ignore = "installs a VPN gateway on PANEL_TEST_VPN_HOST"]
async fn live_105_installs_and_removes_a_gateway() {
    let Some(server) = server() else { return };
    assert_eq!(sh(&server, TRACES).await, "", "the machine is not clean");
    let route = std::env::var("PANEL_TEST_VPN_ROUTE").ok();
    let plan = Plan { endpoint: server.host.clone(), port: 1194, subnet: None, routes: route.iter().map(|r| Net::parse(r).unwrap()).collect() };
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let found = check(&session, &server, &plan, &[]).await.unwrap();
    println!("{found:#?}");
    assert!(found.ready);

    let (mut gateway, keys) = new_gateway(&server, &found.subnet.unwrap(), route);
    let remote = Remote::new(server.clone(), &gateway.id);
    // The second time is what happens after "Go on".
    for _ in 0..2 {
        put(&remote, &gateway, &keys, |line| println!("{line}")).await.unwrap();
    }
    // New settings that OpenVPN refuses: the earlier ones come back.
    let files = "cat /etc/openvpn/server/deployment.conf /etc/openvpn/server/deployment/server.* | sha256sum";
    let before = sh(&server, files).await;
    let broken = pki::server(&keys.ca_key).unwrap();
    remote.settings(&Gateway { ca_cert: "broken".into(), ..gateway.clone() }, &broken, &keys.tls_crypt).await.unwrap();
    let why = remote.start(&gateway).await.unwrap_err();
    assert!(why.contains("The earlier settings are back"), "{why}");
    assert_eq!(sh(&server, files).await, before);
    // The same step once more, as after a lost connection.
    remote.start(&gateway).await.unwrap();
    assert!(remote.uses(&broken).await.is_err());
    assert_eq!(sh(&server, "ls -d /var/lib/deployment-app/vpn/before* /etc/openvpn/server/deployment/*.new 2>/dev/null").await, "");
    let now = state(&remote).await.unwrap();
    println!("{now:?}");
    assert!(now.running && now.at_boot && now.rules && now.since.is_some());
    assert_eq!(now.connected, Some(vec![]));

    // Somebody else's id must neither change nor remove it.
    let stranger = Remote::new(server.clone(), "somebody-else");
    assert!(stranger.packages().await.is_err() && stranger.firewall(&gateway).await.is_err());
    stranger.remove().await.unwrap();
    assert!(state(&stranger).await.unwrap().gone);

    gateway.open_ports = vec![5432];
    remote.firewall(&gateway).await.unwrap();
    assert!(sh(&server, "nft list table inet deployment_vpn").await.contains("5432"));
    gateway.open_ports.clear();
    remote.firewall(&gateway).await.unwrap();
    assert!(!sh(&server, "nft list table inet deployment_vpn; ufw show added 2>/dev/null").await.contains("5432"));
    println!("{}", sh(&server, TRACES).await);

    // Other firewall services empty all rules. They come back, or the VPN stops with them.
    let safe = || async {
        let now = state(&remote).await.unwrap();
        println!("{now:?}");
        assert!(now.rules || !now.running, "the VPN runs without its rules");
        now
    };
    sh(&server, "systemctl restart nftables; sleep 3").await;
    let now = safe().await;
    assert!(now.running && now.rules);
    // Several times: both units reload at once, and ours has to come last.
    for _ in 0..4 {
        sh(&server, "systemctl reload nftables; sleep 1").await;
        assert!(safe().await.rules);
    }
    sh(&server, "systemctl stop nftables; sleep 3").await;
    safe().await;
    sh(&server, "grep -qs ENABLED=yes /etc/ufw/ufw.conf && ufw --force enable; systemctl is-enabled firewalld && systemctl start firewalld; sleep 1").await;
    safe().await;
    remote.firewall(&gateway).await.unwrap();
    remote.start(&gateway).await.unwrap();
    assert!(safe().await.running);

    // The connection breaks while the settings are written and OpenVPN starts.
    let (done, _) = tokio::join!(put(&remote, &gateway, &keys, |_| {}), async {
        for _ in 0..3 {
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
            sh(&server, "pkill -f 'sshd.*root@notty'").await;
        }
    });
    done.unwrap();
    assert!(state(&remote).await.unwrap().running);

    if std::env::var("PANEL_TEST_VPN_KEEP").is_ok() {
        return;
    }
    // A firewall that is stopped at that moment must not keep the port open for later.
    sh(&server, "systemctl stop firewalld").await;
    remote.remove().await.unwrap();
    remote.remove().await.unwrap();
    sh(&server, "systemctl is-enabled firewalld && systemctl start firewalld; sleep 1").await;
    assert_eq!(sh(&server, TRACES).await, "");
    assert!(state(&remote).await.unwrap().gone);
}

/// Two devices (`c1`, `c2`) and a machine in a private network (`far`), each in a network of its
/// own on the same server. `web` answers with the address that it sees.
const PLACES: &str = r#"
place() { ip netns add $1; ip link add v-$1 type veth peer name eth0 netns $1; ip addr add $2.1/24 dev v-$1; ip link set v-$1 up
  ip -n $1 addr add $2.2/24 dev eth0; ip -n $1 link set eth0 up; ip -n $1 link set lo up; }
place c1 10.99.1; place c2 10.99.2; place far 10.55.0
cat > /tmp/vpn-web.pl <<'P'
use IO::Socket::INET; my $s = IO::Socket::INET->new(LocalPort => $ARGV[0], Listen => 5, ReuseAddr => 1) or die;
while (my $c = $s->accept) { my $l = <$c>; print $c "HTTP/1.0 200 OK\r\n\r\nseen as ", $c->peerhost, "\n"; close $c }
P
for port in 8098 8099; do setsid perl /tmp/vpn-web.pl $port >/dev/null 2>&1 </dev/null & done
setsid ip netns exec far perl /tmp/vpn-web.pl 8098 >/dev/null 2>&1 </dev/null &
sleep 1; echo placed"#;
/// With `^`, `pkill` does not find the shell that runs it, which has the same names in its command.
const CLEAR: &str = "pkill -f '^perl /tmp/vpn-web'; pkill -f '^openvpn --config /tmp/vpn-c'; sleep 1; for n in c1 c2 far; do ip netns del $n 2>/dev/null; done; rm -f /tmp/vpn-c1.* /tmp/vpn-c2.* /tmp/vpn-web.pl; true";

async fn get(server: &Server, place: &str, address: &str) -> String {
    sh(server, &format!("ip netns exec {place} curl -s -m 3 http://{address}/")).await
}

#[tokio::test]
#[ignore = "installs a VPN gateway on PANEL_TEST_VPN_HOST, and connects to it"]
async fn live_106_a_removed_device_is_cut_off_and_the_other_stays() {
    let Some(server) = server() else { return };
    sh(&server, CLEAR).await;
    assert_eq!(sh(&server, "pgrep -f '^openvpn --config /tmp/vpn-c'").await, "", "clients of an earlier run are left");
    assert_eq!(sh(&server, TRACES).await, "", "the machine is not clean");
    let (mut gateway, keys) = new_gateway(&server, "10.8.0.0/24", Some("10.55.0.0/24".into()));
    gateway.open_ports = vec![8099];
    let remote = Remote::new(server.clone(), &gateway.id);
    put(&remote, &gateway, &keys, |line| println!("{line}")).await.unwrap();
    assert!(sh(&server, PLACES).await.contains("placed"));

    let mut devices = Vec::new();
    for (place, number) in [("c1", 2), ("c2", 3)] {
        let device = Device {
            id: uuid::Uuid::new_v4().to_string(),
            gateway_id: gateway.id.clone(),
            name: place.into(),
            address: format!("10.8.0.{number}"),
            expires_at: String::new(),
            removing: false,
            created_at: String::new(),
        };
        remote.let_in(&device).await.unwrap();
        gateway.endpoint = format!("10.99.{}.1", number - 1);
        let profile = config::profile(&gateway, &pki::device(&keys.ca_key, &device.id).unwrap(), &keys.tls_crypt);
        let start = format!("umask 077; cat > /tmp/vpn-{place}.ovpn; setsid ip netns exec {place} openvpn --config /tmp/vpn-{place}.ovpn --dev-node /dev/net/tun > /tmp/vpn-{place}.log 2>&1 < /dev/null &");
        service::ssh_session_long_lived(&server).await.unwrap().execute_with_input(&start, profile.as_bytes()).await.unwrap();
        devices.push(device);
    }
    let connected = || async {
        let mut names: Vec<String> = state(&remote).await.unwrap().connected.unwrap().into_iter().map(|c| c.device_id).collect();
        names.sort();
        names
    };
    let mut both: Vec<String> = devices.iter().map(|device| device.id.clone()).collect();
    both.sort();
    for _ in 0..20 {
        if connected().await == both {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    assert_eq!(connected().await, both, "{}", sh(&server, "tail -n 8 /tmp/vpn-c1.log").await);

    assert_eq!(get(&server, "c1", "10.8.0.1:8099").await, "seen as 10.8.0.2", "a port that was added");
    assert_eq!(get(&server, "c1", "10.8.0.1:8098").await, "", "a port that was not added");
    assert_eq!(get(&server, "c1", "10.55.0.2:8098").await, "seen as 10.55.0.1", "the private network sees the gateway");
    assert_eq!(get(&server, "c1", "10.55.0.1:8099").await, "seen as 10.8.0.2", "the server's address in the private network");
    assert_eq!(get(&server, "c1", "10.55.0.1:8098").await, "", "a closed port through the private network");
    assert_eq!(sh(&server, "ip netns exec c1 ping -c1 -W2 10.8.0.3 >/dev/null && echo reached").await, "", "one device reaches another");

    remote.shut_out(&devices[0].id).await.unwrap();
    remote.shut_out(&devices[0].id).await.unwrap();
    assert_eq!(connected().await, [devices[1].id.clone()]);
    // Long enough for the device to try again.
    tokio::time::sleep(std::time::Duration::from_secs(12)).await;
    assert_eq!(connected().await, [devices[1].id.clone()], "it came back");
    assert_eq!(get(&server, "c1", "10.8.0.1:8099").await, "");
    assert_eq!(get(&server, "c2", "10.8.0.1:8099").await, "seen as 10.8.0.3");

    // A removal that was cut off, and then "Go on": who was allowed still is, and nobody else.
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES (?, 'throwaway', 'h', 'u', '')").bind(&server.id).execute(&pool).await.unwrap();
    repository::insert(&pool, &gateway).await.unwrap();
    for device in &devices {
        repository::insert_device(&pool, device).await.unwrap();
    }
    repository::set_device_removing(&pool, &devices[0].id).await.unwrap();
    remote.remove().await.unwrap();
    put(&remote, &gateway, &keys, |_| {}).await.unwrap();
    devices::let_all_in(&pool, &remote, &gateway.id).await.unwrap();
    assert_eq!(sh(&server, "ls /etc/openvpn/server/deployment/ccd").await, devices[1].id);

    // As many ports as the app allows, for the limit of ufw.
    gateway.open_ports = (9000..).take(crate::vpn::firewall::MOST_OPEN_PORTS).collect();
    remote.firewall(&gateway).await.unwrap();

    remote.remove().await.unwrap();
    sh(&server, CLEAR).await;
    assert_eq!(sh(&server, "pgrep -f '^openvpn --config /tmp/vpn-c'").await, "", "clients of an earlier run are left");
    assert_eq!(sh(&server, TRACES).await, "");
}
