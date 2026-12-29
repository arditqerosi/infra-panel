//! The privacy test against a real nginx, on the throwaway machine PANEL_TEST_VPN_HOST with Docker.
//! It takes ports 80, 443 and 8099 there, and gives them back.

use super::gateway_live_tests::{server, sh};
use super::probe::{decide, outside_from_here, outside_from_server, Answer, From, Outside, Verdict};
use crate::server::service;
use std::net::IpAddr;

const DOMAIN: &str = "staging.example.com";
const PAGE: Answer = Answer::Answers { status: 200 };

const START: &str = r#"set -e
mkdir -p /tmp/probe-test && cd /tmp/probe-test
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout key.pem -out cert.pem -days 1 -subj /CN=staging.example.com 2>/dev/null
echo '' > rule.conf
cat > default.conf <<'N'
server { listen 80 default_server; return 301 https://$host$request_uri; }
server { listen 443 ssl default_server; ssl_certificate /t/cert.pem; ssl_certificate_key /t/key.pem; include /t/rule.conf; root /usr/share/nginx/html; }
N
docker rm -f probe-test probe-port >/dev/null 2>&1 || true
docker run -d --name probe-test -p 80:80 -p 443:443 -v /tmp/probe-test:/t -v /tmp/probe-test/default.conf:/etc/nginx/conf.d/default.conf nginx:alpine >/dev/null
sleep 2; echo started"#;

const STOP: &str = "docker rm -f probe-test probe-port >/dev/null 2>&1; rm -f /tmp/probe-test/key.pem /tmp/probe-test/cert.pem /tmp/probe-test/rule.conf /tmp/probe-test/default.conf; rmdir /tmp/probe-test; true";

#[tokio::test]
#[ignore = "starts nginx in Docker on PANEL_TEST_VPN_HOST"]
async fn live_107_public_private_and_a_port_past_the_rule() {
    let Some(server) = server() else { return };
    assert_eq!(sh(&server, "ss -ltnH '( sport = :80 or sport = :443 or sport = :8099 )'").await, "", "the ports are in use");
    let address: IpAddr = server.host.parse().unwrap();
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let paths = ["/health".to_string()];
    let look = || async {
        let (here, itself) = tokio::join!(
            outside_from_here(DOMAIN, address, 22, &[8099], &paths),
            outside_from_server(&session, DOMAIN, address, From::ItSelf, 22, &[8099], &paths),
        );
        (here, itself)
    };
    let rule = |text: &str| format!("echo '{text}' > /tmp/probe-test/rule.conf && docker exec probe-test nginx -t 2>&1 | grep -c successful; docker exec probe-test nginx -s reload 2>/dev/null; sleep 1");
    let verdict = |outside: Outside| decide(vec![outside], Some(PAGE)).verdict;

    let started = sh(&server, START).await;
    let (open, open_itself) = look().await;
    sh(&server, &rule("allow 10.8.0.0/24; deny all; location /health { return 200; }")).await;
    let (path, path_itself) = look().await;
    sh(&server, &rule("allow 10.8.0.0/24; deny all;")).await;
    let (closed, closed_itself) = look().await;
    sh(&server, "docker run -d --name probe-port -p 8099:80 nginx:alpine >/dev/null; sleep 1").await;
    let (port, _) = look().await;
    sh(&server, "docker rm -f probe-port >/dev/null").await;
    sh(&server, &rule("return 444;")).await;
    let (hung_up, hung_up_itself) = look().await;
    sh(&server, STOP).await;
    let (gone, _) = look().await;

    assert_eq!(started, "started");
    assert_eq!((&open.https, &open.http, open.alive), (&PAGE, &Answer::OnlyHttps, true));
    assert_eq!((&open_itself.https, &open_itself.http, open_itself.alive), (&PAGE, &Answer::OnlyHttps, true));
    assert_eq!((verdict(open), verdict(open_itself)), (Verdict::Public, Verdict::Unknown));
    assert_eq!((path.https.clone(), path.paths[0].https.clone(), verdict(path)), (Answer::Refuses { why: "403 Forbidden".into() }, PAGE, Verdict::Public));
    assert_eq!((&path_itself.https, &path_itself.paths[0].https), (&Answer::Refuses { why: "403 Forbidden".into() }, &PAGE));
    assert_eq!((verdict(closed), verdict(closed_itself)), (Verdict::VpnOnly, Verdict::VpnOnly));
    assert_eq!((port.open_ports.clone(), verdict(port)), (vec![8099], Verdict::Public));
    assert!(matches!(hung_up.https, Answer::Refuses { .. }) && matches!(hung_up_itself.https, Answer::Refuses { .. }), "{hung_up:?} {hung_up_itself:?}");
    assert!(matches!(gone.https, Answer::Refuses { .. }), "{gone:?}");
    assert_eq!(sh(&server, "ls -d /tmp/probe-test 2>/dev/null; docker ps -a --format '{{.Names}}' | grep probe; true").await, "");
}

#[tokio::test]
#[ignore = "looks at PANEL_TEST_VPN_HOST, with one container that publishes port 8098"]
async fn live_108_what_leads_to_a_domain() {
    let Some(server) = server() else { return };
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let start = "docker run -d --name probe-look -p 8098:80 --label com.docker.compose.project.working_dir=/srv/probe nginx:alpine >/dev/null; sleep 1";
    sh(&server, start).await;
    sh(&server, "mkdir -p /srv/probe && ln -sfn /srv/probe /srv/probe-link").await;
    let look = |folder: Option<&'static str>| super::domain::look::look(&session, DOMAIN, folder, 22);
    let (found, link, elsewhere, none) = (look(Some("/srv/probe")).await, look(Some("/srv/probe-link")).await, look(Some("/srv/other")).await, look(None).await);
    sh(&server, "docker rm -f probe-look >/dev/null; rm /srv/probe-link; rmdir /srv/probe").await;
    let (found, link) = (found.unwrap(), link.unwrap());
    println!("{found:#?}");
    assert_eq!((found.ready, found.ports, link.ports), (false, vec![8098], vec![8098]));
    for unsure in [elsewhere.unwrap(), none.unwrap()] {
        assert!(unsure.ready && unsure.ports.is_empty() && unsure.unsure.contains(&8098), "{unsure:#?}");
    }
    assert!(found.findings.iter().any(|f| f.title == "Docker" && f.detail.contains("real address")), "its rules are loaded");
}

/// - PANEL_TEST_CONTEXT: a throwaway cluster with the Ingress web/web for staging.example.com, whose
///   Traefik keeps the address of a visitor
/// - PANEL_TEST_VPN_HOST: a machine in the same private network
/// - PANEL_TEST_VPN_ROUTE: that network
#[tokio::test]
#[ignore = "looks at the Ingress web/web of PANEL_TEST_CONTEXT, from PANEL_TEST_VPN_HOST"]
async fn live_109_the_way_to_an_ingress() {
    let (Some(server), Ok(route), Ok(context)) = (server(), std::env::var("PANEL_TEST_VPN_ROUTE"), std::env::var("PANEL_TEST_CONTEXT")) else { return };
    let options = kube::config::KubeConfigOptions { context: Some(context), ..Default::default() };
    let client = kube::Client::try_from(kube::Config::from_kubeconfig(&options).await.unwrap()).unwrap();
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let gateway = crate::vpn::model::Gateway { routes: vec![route], ..crate::vpn::model::tests::gateway() };
    let found = super::domain::cluster::look(&client, &session, &gateway, "web", "web", DOMAIN).await.unwrap();
    println!("{found:#?}");
    assert!(found.ready && found.proxy == Some(super::domain::lines::Proxy::Traefik));
    assert_eq!(found.ways[0].allow, format!("{}/32", server.host), "the cluster sees this address, and only it may get in");
    // `PANEL_TEST_ROUTE`: the cluster also has an IngressRoute of Traefik for the domain.
    let gaps = if std::env::var("PANEL_TEST_ROUTE").is_ok() { 1 } else { 0 };
    assert_eq!(found.gaps.len(), gaps, "the dashboard of Traefik is none");
    let none = super::domain::cluster::look(&client, &session, &crate::vpn::model::tests::gateway(), "web", "web", DOMAIN).await.unwrap();
    assert!(!none.ready && none.ways.is_empty(), "a gateway without a route");
    assert!(super::domain::cluster::look(&client, &session, &gateway, "web", "web", "other.example.com").await.is_err());
}
