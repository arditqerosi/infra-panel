use super::*;

#[test]
fn every_proxy_gets_the_range_and_caddy_asks_the_rule_first() {
    let all = lines("staging.example.com", "10.8.0.0/24");
    assert!(all.iter().all(|one| one.text.contains("10.8.0.0/24")));
    let caddy = &all.iter().find(|one| one.proxy == Proxy::Caddy).unwrap().text;
    let at = |part: &str| caddy.find(part).unwrap();
    assert!(at("route {") < at("respond @outside 403") && at("respond @outside 403") < at("handle {"), "{caddy}");
}
