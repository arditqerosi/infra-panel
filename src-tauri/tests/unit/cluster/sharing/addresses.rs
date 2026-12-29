use super::*;
use serde_json::json;

fn ingress(namespace: &str, host: Option<&str>, path: &str) -> Ingress {
    serde_json::from_value(json!({
        "metadata": { "name": "web", "namespace": namespace },
        "spec": { "ingressClassName": "traefik", "rules": [{ "host": host, "http": { "paths": [
            { "path": path, "pathType": "Prefix", "backend": { "service": { "name": "web", "port": { "number": 80 } } } },
        ] } }] },
    }))
    .unwrap()
}

#[test]
fn two_projects_with_one_address_are_told() {
    let found = problems(&[ingress("shop", Some("Example.test"), "/"), ingress("blog", Some("example.test"), "")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].namespaces, ["blog", "shop"]);
    assert!(found[0].text.contains("example.test"), "{}", found[0].text);
}

#[test]
fn different_hosts_or_paths_or_one_namespace_are_fine() {
    let fine = [
        ingress("shop", Some("shop.test"), "/"),
        ingress("shop", Some("shop.test"), "/"),
        ingress("blog", Some("blog.test"), "/"),
        ingress("blog", Some("shop.test"), "/blog"),
    ];
    assert_eq!(problems(&fine), []);
}

#[test]
fn an_ingress_without_a_host_is_told() {
    let found = problems(&[ingress("shop", None, "/"), ingress("blog", Some("blog.test"), "/")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].namespaces, ["shop"]);
    // Two of them also want the same thing.
    assert_eq!(problems(&[ingress("shop", None, "/"), ingress("blog", None, "/")]).len(), 3);
}

#[test]
fn a_default_backend_answers_for_every_address() {
    let all: Ingress = serde_json::from_value(json!({
        "metadata": { "name": "all", "namespace": "shop" },
        "spec": { "defaultBackend": { "service": { "name": "web", "port": { "number": 80 } } } },
    }))
    .unwrap();
    assert_eq!(problems(&[all]).len(), 1);
}
