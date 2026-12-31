use super::*;
use crate::vpn::model::tests::gateway;
use serde_json::{json, Value};

const DOMAIN: &str = "staging.example.com";

fn ingress(name: &str, host: Option<&str>, more: Value) -> Ingress {
    let mut whole = json!({
        "metadata": { "name": name, "namespace": "web", "uid": name },
        "spec": { "ingressClassName": "traefik", "rules": [{ "host": host, "http": { "paths": [
            { "path": "/", "pathType": "Prefix", "backend": { "service": { "name": "web", "port": { "number": 80 } } } },
            { "path": format!("/{name}"), "pathType": "Prefix", "backend": { "service": { "name": "web", "port": { "number": 80 } } } },
            { "path": "/v1(/|$)(.*)", "pathType": "ImplementationSpecific", "backend": { "service": { "name": "web", "port": { "number": 80 } } } },
        ] } }] },
        "status": { "loadBalancer": { "ingress": [{ "ip": "10.0.0.5" }, { "ip": "203.0.113.24" }] } },
    });
    for (key, value) in more.as_object().unwrap() {
        whole["metadata"][key] = value.clone();
    }
    serde_json::from_value(whole).unwrap()
}

fn service(name: &str, kind: &str, port: i32, node_port: i32, policy: &str) -> Service {
    serde_json::from_value(json!({ "metadata": { "name": name, "namespace": "kube-system" }, "status": { "loadBalancer": { "ingress": if kind == "LoadBalancer" { json!([{ "ip": "203.0.113.24" }]) } else { json!([]) } } }, "spec": { "type": kind, "externalTrafficPolicy": policy, "ports": [{ "port": port, "nodePort": node_port, "protocol": "TCP" }] } })).unwrap()
}

fn node(address: &str) -> Node {
    serde_json::from_value(json!({ "metadata": { "name": address }, "status": { "addresses": [{ "type": "InternalIP", "address": address }, { "type": "ExternalIP", "address": "203.0.113.30" }] } })).unwrap()
}

fn facts(ingresses: Vec<Ingress>, policy: &str) -> Facts {
    Facts { ingresses, services: vec![service("traefik", "LoadBalancer", 443, 30443, policy), service("api", "NodePort", 8080, 31000, "Cluster")], nodes: vec![node("10.0.0.5"), node("10.0.0.6"), node("192.168.7.1")], named: vec![], routes: vec![] }
}

fn way() -> Vec<Way> {
    vec![Way { target: "10.0.0.5".parse().unwrap(), allow: "10.0.0.9/32".into() }]
}

fn level(look: &ClusterLook, title: &str) -> Option<Level> {
    look.findings.iter().find(|f| f.title == title).map(|f| f.level)
}

#[test]
fn a_cluster_that_is_ready() {
    let chosen = ingress("blog", Some(DOMAIN), json!({}));
    let look = judge(&facts(vec![chosen.clone()], "Local"), &chosen, DOMAIN, way(), &[]);
    assert_eq!((look.ready, look.proxy, look.addresses.clone(), look.unsure.clone()), (true, Some(Proxy::Traefik), vec!["203.0.113.24".to_string(), "203.0.113.30".to_string()], vec![31000]));
    assert_eq!(look.paths, ["/blog", "/v1", "/v1/"]);
    assert!(look.gaps.is_empty());
    for absent in ["The cluster may hide who a visitor is", "Other Ingresses for this domain", "This Ingress has more domains", "Who writes this Ingress"] {
        assert_eq!(level(&look, absent), None, "{absent}");
    }
}

#[test]
fn what_leads_past_the_rule_is_named() {
    let chosen = ingress("blog", Some(DOMAIN), json!({}));
    let all = vec![chosen.clone(), ingress("api", Some("*.example.com"), json!({})), ingress("any", None, json!({})), ingress("other", Some("other.example.com"), json!({}))];
    let look = judge(&facts(all, "Cluster"), &chosen, DOMAIN, way(), &[]);
    let others = look.findings.iter().find(|f| f.title == "Other Ingresses for this domain").unwrap();
    assert_eq!(others.items, ["web/api", "web/any"]);
    assert_eq!(look.paths, ["/any", "/api", "/blog", "/v1", "/v1/"]);
    assert_eq!(level(&look, "The cluster may hide who a visitor is"), Some(Level::Warning));
    assert!(!judge(&facts(vec![chosen.clone()], "Local"), &chosen, DOMAIN, vec![], &[]).ready, "no way for the devices");
}

#[test]
fn who_writes_the_ingress() {
    let of = |more| writer("Ingress", &ingress("blog", None, more).metadata);
    assert_eq!(of(json!({ "annotations": { "meta.helm.sh/release-name": "blog" } })), Some("Helm"));
    assert_eq!(of(json!({ "labels": { "kustomize.toolkit.fluxcd.io/name": "apps", "app.kubernetes.io/managed-by": "Helm" } })), Some("Flux"));
    assert_eq!(of(json!({ "managedFields": [{ "manager": "argocd-controller" }] })), Some("Argo CD"));
    assert_eq!(of(json!({ "managedFields": [{ "manager": "argocd-application-controller" }] })), Some("Argo CD"));
    assert_eq!(of(json!({ "managedFields": [{ "manager": "kubectl-client-side-apply" }] })), None);
}

#[cfg(unix)]
#[test]
fn only_addresses_with_a_route_are_ways() {
    let chosen = ingress("blog", Some(DOMAIN), json!({}));
    let gateway = Gateway { routes: vec!["10.0.0.0/24".into()], ..gateway() };
    let found = targets(&facts(vec![], "Local"), &chosen, &gateway).unwrap();
    assert_eq!(found, ["10.0.0.5".parse::<Ipv4Addr>().unwrap(), "10.0.0.6".parse().unwrap()]);
    let text = "way=10.0.0.6 10.0.0.9\nway=10.0.0.5 10.0.0.9\nway=x y\nend\n";
    let ways = read_ways(text, &found).unwrap();
    assert_eq!((ways[0].clone(), ways.len()), (way()[0].clone(), 2));
    assert!(read_ways("way=10.0.0.6 10.0.0.9\n", &found).is_err(), "it broke off");
    let output = std::process::Command::new("sh").args(["-n", "-c", &script(&found)]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn the_lines_let_only_the_gateway_in() {
    let all = lines("web", "10.0.0.9/32");
    assert!(all.iter().all(|one| one.text.matches("10.0.0.9/32").count() == 1));
    assert!(all[0].text.contains("namespace: web\n") && all[0].text.contains(": web-vpn-only@kubernetescrd\n"));
}

#[test]
fn a_way_from_the_window_is_checked() {
    let gateway = Gateway { routes: vec!["10.0.0.0/24".into()], ..gateway() };
    let way = |target: &str, allow: &str| Way { target: target.parse().unwrap(), allow: allow.into() }.check(&gateway);
    assert!(way("10.0.0.5", "10.0.0.9/32").is_ok());
    for (target, allow) in [("10.0.1.5", "10.0.0.9/32"), ("10.0.0.5", "0.0.0.0/0"), ("10.0.0.5", "10.0.0.0/24"), ("10.0.0.5", "x\n10.0.0.9/32")] {
        assert!(way(target, allow).is_err(), "{target} {allow}");
    }
}

#[test]
fn a_pattern_is_asked_at_its_start_or_named_as_a_gap() {
    let of = |path: &str| askable(path).map(|all| all.join(" "));
    for (path, asked) in [("/", "/"), ("/api", "/api"), ("/api/", "/api/"), ("/api(/|$)(.*)", "/api /api/"), ("/api/?(.*)", "/api /api/"), ("/(.*)", "/"), ("^/api/.*", "/api /api/")] {
        assert_eq!(of(path).as_deref(), Some(asked), "{path}");
    }
    assert!(["/v(1|2)/x", "/[a-z]+", "~x"].into_iter().all(|path| askable(path).is_none()));

    let mut api = ingress("api", Some(DOMAIN), json!({}));
    api.spec.as_mut().unwrap().rules.as_mut().unwrap()[0].http.as_mut().unwrap().paths[1].path = Some("/v(1|2)".into());
    let chosen = ingress("blog", Some(DOMAIN), json!({}));
    let gaps = |api: Ingress| judge(&facts(vec![chosen.clone(), api], "Local"), &chosen, DOMAIN, way(), &[]).gaps;
    assert!(gaps(api.clone())[0].contains("/v(1|2) of web/api"));
    api.metadata.annotations = Some([(ALLOWED.to_string(), "10.0.0.9/32".to_string())].into());
    assert!(gaps(api.clone()).is_empty());
    api.metadata.annotations = Some([(ALLOWED.to_string(), "10.0.0.9/32,0.0.0.0/0".to_string())].into());
    assert_eq!(gaps(api).len(), 1);
}

#[test]
fn an_address_of_the_application_itself_is_asked_too() {
    let chosen = ingress("blog", Some(DOMAIN), json!({}));
    let mut all = facts(vec![chosen.clone()], "Local");
    let own = |name: &str, namespace: &str, kind: &str, labels: Value| -> Service {
        serde_json::from_value(json!({ "metadata": { "name": name, "namespace": namespace }, "spec": { "type": kind, "selector": labels, "ports": [{ "port": 8443, "nodePort": 32000 }] },
            "status": { "loadBalancer": { "ingress": if kind == "LoadBalancer" { json!([{ "ip": "203.0.113.50" }, { "hostname": "lb.example.net" }]) } else { json!([]) } } } })).unwrap()
    };
    all.services = vec![all.services[0].clone(), own("web", "web", "ClusterIP", json!({ "app": "web", "tier": "front" })), own("web-public", "web", "LoadBalancer", json!({ "app": "web", "track": "stable" })), own("other", "db", "LoadBalancer", json!({ "app": "web" }))];
    assert_eq!(names_to_resolve(&all, DOMAIN), ["lb.example.net"]);
    let look = judge(&all, &chosen, DOMAIN, way(), &[]);
    assert!(look.addresses.contains(&"203.0.113.50".to_string()));
    assert_eq!(look.unsure, [8443, 32000]);
    assert_eq!(look.findings.iter().find(|f| f.title == "The application has an address of its own").unwrap().items, ["web/web-public"]);
}

#[test]
fn a_gateway_on_a_node_is_refused() {
    let chosen = ingress("blog", Some(DOMAIN), json!({}));
    let look = judge(&facts(vec![chosen.clone()], "Local"), &chosen, DOMAIN, vec![Way { target: "10.0.0.5".parse().unwrap(), allow: "10.0.0.6/32".into() }], &[]);
    assert!(!look.ready && look.gaps.len() == 1);
}

#[test]
fn routes_that_are_no_ingress() {
    let of = |spec: Value| route_serves(&serde_json::from_value(json!({ "metadata": { "name": "r" }, "spec": spec })).unwrap(), DOMAIN);
    let traefik = |rule: &str, entry: &str| of(json!({ "entryPoints": [entry], "routes": [{ "match": rule }] }));
    assert!(traefik("Host(`staging.example.com`) && PathPrefix(`/x`)", "websecure") && traefik("PathPrefix(`/x`)", "web") && traefik("HostRegexp(`.+`)", "web"));
    assert!(!traefik("Host(`example.com`)", "web") && !traefik("PathPrefix(`/dashboard`)", "traefik"));
    assert!(of(json!({ "hostnames": ["*.example.com"] })) && of(json!({})) && !of(json!({ "hostnames": ["example.com"] })));
}
