use super::*;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

#[test]
fn a_finding_names_its_workload() {
    assert_eq!(of_key("data:StatefulSet:shop/db"), Some(("shop", "db")));
    assert_eq!(of_key("control"), None);
}

#[test]
fn the_service_with_an_address_comes_first() {
    let pod: Pod = yaml("metadata: { labels: { app: db, extra: x } }");
    let services: Vec<Service> = yaml(
        "[{ metadata: { name: a-headless }, spec: { clusterIP: None, selector: { app: db }, ports: [{ port: 5432 }] } },
          { metadata: { name: db }, spec: { clusterIP: 10.0.0.1, selector: { app: db }, ports: [{ port: 9187 }, { port: 5433, targetPort: 5432 }] } },
          { metadata: { name: a-other }, spec: { clusterIP: 10.0.0.2, selector: { app: web }, ports: [{ port: 5432 }] } },
          { metadata: { name: a-nothing }, spec: { clusterIP: 10.0.0.3, ports: [{ port: 5432 }] } }]",
    );
    assert_eq!(in_front(&services, &pod), Some(("db", 5433)));
    assert_eq!(in_front(&services[..1], &pod), Some(("a-headless", 5432)));
    assert_eq!(in_front(&services[2..], &pod), None);
}

#[test]
fn a_password_in_the_open_is_no_secret() {
    let of = |env: &str| yaml::<Container>(&format!("{{ name: a, env: [{{ name: POSTGRES_PASSWORD, {env} }}] }}"));
    assert_eq!(password_from(&of("value: only-a-test")), None);
    assert_eq!(password_from(&of("valueFrom: { secretKeyRef: { name: s, key: k } }")), Some(("s", "k")));
}

#[test]
fn small_servers_are_named() {
    let of = |cpu: &str, memory: &str| yaml::<Node>(&format!("status: {{ capacity: {{ cpu: '{cpu}', memory: {memory} }}, conditions: [{{ type: Ready, status: 'True' }}] }}"));
    assert!(!too_small(&of("4", "3900000Ki")) && too_small(&of("2", "8Gi")) && too_small(&of("4", "2Gi")));
    assert!(open(&of("4", "8Gi")) && !open(&yaml("metadata: {}")));
}
