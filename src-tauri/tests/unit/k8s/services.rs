use super::*;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

fn service(name: &str, spec: &str) -> Service {
    yaml(&format!("metadata: {{ name: {name}, namespace: shop }}\nspec: {spec}"))
}

fn slice(service: &str, endpoints: &str) -> EndpointSlice {
    yaml(&format!(
        "metadata: {{ name: {service}-x, namespace: shop, labels: {{ kubernetes.io/service-name: {service} }} }}\naddressType: IPv4\nendpoints: {endpoints}"
    ))
}

#[test]
fn says_which_pods_answer_and_who_has_none() {
    let services = vec![
        service("api", "{ clusterIP: 10.0.0.1, selector: { app: api }, ports: [{ name: http, port: 80, targetPort: 8080 }] }"),
        service("early", "{ clusterIP: None, selector: { app: early }, publishNotReadyAddresses: true }"),
        service("lost", "{ selector: { app: lost } }"),
        service("manual", "{ ports: [{ port: 53, protocol: UDP }] }"),
        service("outside", "{ type: ExternalName, externalName: db.example.com, selector: { app: x } }"),
    ];
    let slices = vec![
        slice("api", "[{ addresses: [10.1.0.1], conditions: { ready: true }, targetRef: { kind: Pod, name: api-1 } }, { addresses: [10.1.0.2], conditions: { ready: false }, targetRef: { kind: Pod, name: api-2 } }]"),
        slice("api", "[{ addresses: ['fd00::1'], targetRef: { kind: Pod, name: api-1 } }]"),
        slice("early", "[{ addresses: [10.1.0.3], conditions: { ready: true, serving: false }, targetRef: { kind: Pod, name: early-0 } }]"),
        slice("manual", "[{ addresses: [192.0.2.7] }]"),
    ];
    let list = build(services, Some(&slices), None);
    let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["early", "lost", "api", "manual", "outside"], "problems come first");
    let find = |name: &str| list.iter().find(|s| s.name == name).unwrap();
    let pod = |name: &str, ready| ServicePod { name: name.into(), ready };
    assert_eq!(find("api").pods, Some(vec![pod("api-1", true), pod("api-2", false)]));
    assert_eq!(find("api").ports, ["TCP/80 → 8080 (http)"]);
    assert_eq!(find("early").problem.as_deref(), Some("Its only pod is not ready"));
    assert_eq!(find("early").kind, "Headless");
    assert_eq!(find("lost").problem.as_deref(), Some("No running pod matches its selector"));
    assert_eq!(find("manual").pods, Some(vec![pod("192.0.2.7", true)]));
    assert!(find("outside").problem.is_none() && find("outside").selector.is_none());
}

#[test]
fn without_endpoint_slices_nothing_is_claimed() {
    let list = build(vec![service("api", "{ selector: { app: api } }")], None, None);
    assert!(list[0].pods.is_none() && list[0].problem.is_none());
    assert!(build(vec![service("api", "{}")], None, Some(&["other".to_string()])).is_empty());
}
