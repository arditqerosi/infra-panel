//! The rule that the app writes itself, on throwaway machines only.
//!
//! - PANEL_TEST_VPN_HOST: a Debian or Ubuntu with nginx installed as a service, and its user root
//! - PANEL_TEST_CONTEXT: a throwaway cluster with the Ingress web/web of Traefik

use super::domain::cluster::Way;
use super::domain::{nginx, rule, InCluster};
use super::gateway_live_tests::{server, sh};

#[tokio::test]
#[ignore = "changes nginx on PANEL_TEST_VPN_HOST"]
async fn live_110_writes_the_rule_into_nginx_and_takes_it_back() {
    let Some(server) = server() else { return };
    let site = "/etc/nginx/sites-available/vpn-rule";
    sh(&server, &format!("printf 'server {{\\n    listen 8097;\\n    server_name rule.example.com;\\n    location / {{ return 204; }}\\n    location /page {{ alias /etc/hostname; }}\\n}}\\n' > {site}; chmod 640 {site}; ln -sf {site} /etc/nginx/sites-enabled/; systemctl reload nginx; sleep 1")).await;
    let code = "curl -s -o /dev/null -w '%{http_code}' -H 'Host: rule.example.com' http://127.0.0.1:8097/page";
    let (before, rights) = (sh(&server, &format!("cat {site}")).await, sh(&server, &format!("stat -c %a%U {site}")).await);
    assert_eq!(sh(&server, code).await, "200");

    let add = nginx::plan(&server, "rule.example.com", "10.8.0.0/24").await.unwrap();
    assert!(!add.plan.on);
    nginx::change(&server, &add).await.unwrap();
    assert_eq!(sh(&server, &format!("sleep 1; {code}")).await, "403");
    assert_eq!(sh(&server, &format!("stat -c %a%U {site}")).await, rights);
    nginx::change(&server, &add).await.expect("the answer was lost, so it runs again");
    sh(&server, &format!("echo '# by hand' >> {site}")).await;
    assert!(nginx::change(&server, &add).await.unwrap_err().contains("changed since you looked"));
    sh(&server, &format!("sed -i '$d' {site}")).await;

    // nginx refuses this one, so the earlier file has to come back.
    let bad = nginx::plan(&server, "rule.example.com", "10.8.0.0/24").await.unwrap().with_text("server { nonsense; }");
    let now = sh(&server, &format!("cat {site}")).await;
    assert!(nginx::change(&server, &bad).await.unwrap_err().contains("earlier files are back"));
    assert_eq!(sh(&server, &format!("cat {site}")).await, now);

    let off = nginx::plan(&server, "rule.example.com", "10.8.0.0/24").await.unwrap();
    assert!(off.plan.on);
    nginx::change(&server, &off).await.unwrap();
    assert_eq!((sh(&server, &format!("sleep 1; {code}")).await.as_str(), sh(&server, &format!("cat {site}")).await), ("200", before));
    sh(&server, &format!("rm {site} /etc/nginx/sites-enabled/vpn-rule; systemctl reload nginx")).await;
}

#[tokio::test]
#[ignore = "changes the Ingress web/web of PANEL_TEST_CONTEXT"]
async fn live_111_writes_the_rule_into_an_ingress_and_takes_it_back() {
    let (Some(server), Ok(context)) = (server(), std::env::var("PANEL_TEST_CONTEXT")) else { return };
    let options = kube::config::KubeConfigOptions { context: Some(context), ..Default::default() };
    let client = kube::Client::try_from(kube::Config::from_kubeconfig(&options).await.unwrap()).unwrap();
    let target: std::net::Ipv4Addr = std::env::var("PANEL_TEST_INGRESS_ADDRESS").unwrap().parse().unwrap();
    let place = InCluster { cluster_id: "c".into(), namespace: "web".into(), ingress: "web".into(), way: Way { target, allow: format!("{}/32", server.host) } };
    let code = format!("curl -s -m 5 -o /dev/null -w '%{{http_code}}' -H 'Host: staging.example.com' http://{target}/");
    let from_here = || async {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        client.get(format!("http://{target}/")).header("host", "staging.example.com").send().await.unwrap().status().as_u16()
    };
    assert_eq!(from_here().await, 200);
    rule::live_change(&client, &place, false).await.unwrap();
    assert_eq!((from_here().await, sh(&server, &code).await.as_str()), (403, "200"), "only the gateway gets in");
    assert!(rule::live_change(&client, &place, false).await.is_err(), "it is there already");
    rule::live_change(&client, &place, true).await.unwrap();
    assert_eq!(from_here().await, 200);
}
