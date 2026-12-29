use super::*;

fn spec() -> Previews {
    serde_norway::from_str(
        r#"
images: ["ghcr.io/acme/shop:{version}", "acme/db:1", "registry.example.net/x:1"]
image_secret: ghcr
workdir: ./infra
env: { MODE: test, PREVIEW_HOST: stolen, PREVIEW_SECRET: known }
open: [{ path: /, service: web, port: 80 }]
steps:
  - { id: deploy, name: Deploy, run: "echo $(date)", env: { A: "$(B)" } }
  - { id: data, run: ./data.sh }
"#,
    )
    .unwrap()
}

fn with<T>(place: Place, work: impl FnOnce(&NewCopy) -> T) -> T {
    let spec = spec();
    let registries = BTreeSet::from(["ghcr.io", "registry-1.docker.io"].map(String::from));
    work(&NewCopy {
        namespace: "shop-pr-login",
        name: "login",
        project: "shop",
        host: "login.preview.example.com",
        version: "abc",
        password: "secretpassword12345",
        spec: &spec,
        place: &place,
        registry: Some(("bot".into(), "token".into())),
        registries: &registries,
    })
}

fn one<'a>(all: &'a [Value], kind: &str, name: &str) -> &'a Value {
    all.iter().find(|o| o["kind"] == kind && o["metadata"]["name"] == name).unwrap_or_else(|| panic!("{kind} {name}"))
}

/// With any of these a copy could reach past itself.
#[test]
fn the_role_of_a_copy_has_nothing_that_reaches_production() {
    let role = role();
    let text = role["rules"].to_string();
    for forbidden in ["ingresses", "networkpolicies", "middlewares", "certificates", "roles", "endpoints", "nodes", "token", "escalate", "bind", "\"*\""] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
    let file = include_str!("../../../../../deploy/panel-rbac.yaml");
    let same = file.split("\n---\n").filter_map(|part| serde_norway::from_str::<Value>(part).ok()).find(|o| o["metadata"]["name"] == COPY_ROLE && o["kind"] == "ClusterRole");
    assert_eq!(same.expect("deploy/panel-rbac.yaml has the role")["rules"], role["rules"]);
}

#[test]
fn a_copy_opens_no_port_and_gets_no_priority() {
    let all = with(Place::default(), of_copy);
    let hard = &one(&all, "ResourceQuota", "preview")["spec"]["hard"];
    assert_eq!((&hard["services.loadbalancers"], &hard["services.nodeports"]), (&json!("0"), &json!("0")));
    assert_eq!((&hard["limits.memory"], &hard["pods"]), (&json!("2304Mi"), &json!("16")));
    let scope = |all: &[Value]| one(all, "ResourceQuota", "no-priority")["spec"]["scopeSelector"]["matchExpressions"][0].clone();
    assert_eq!(scope(&all)["operator"], "Exists");
    let usual = with(Place { usual_priority: Some("normal".into()), ..Default::default() }, of_copy);
    assert_eq!(scope(&usual), json!({ "scopeName": "PriorityClass", "operator": "NotIn", "values": ["normal"] }));
}

#[test]
fn the_password_is_never_in_the_namespace_of_the_copy() {
    let all = with(Place::default(), of_copy);
    for object in all.iter().filter(|o| o["metadata"]["namespace"] == "shop-pr-login") {
        assert!(!object.to_string().contains("secretpassword"), "{object}");
    }
    let rule = one(&all, "Middleware", "shop-pr-login");
    assert_eq!(rule["metadata"]["namespace"], HOME);
    assert_eq!(password_in(rule).as_deref(), Some("secretpassword12345"));
    let ingress = one(&all, "Ingress", "preview");
    assert_eq!(ingress["metadata"]["annotations"][MIDDLEWARES], "previews-shop-pr-login@kubernetescrd,previews-noindex@kubernetescrd");
    assert_eq!(ingress["spec"]["tls"], json!([{ "hosts": ["login.preview.example.com"] }]));
}

#[test]
fn a_certificate_of_its_own_is_asked_for_only_when_wanted() {
    let all = with(Place { own_certificate: true, class: Some("traefik".into()), ..Default::default() }, of_copy);
    let ingress = one(&all, "Ingress", "preview");
    assert_eq!(ingress["metadata"]["annotations"]["cert-manager.io/cluster-issuer"], HOME);
    assert_eq!((&ingress["spec"]["tls"][0]["secretName"], &ingress["spec"]["ingressClassName"]), (&json!("preview-tls"), &json!("traefik")));
    assert!(one(&all, "Ingress", "preview-http")["spec"].get("tls").is_none());
}

#[test]
fn private_images_get_a_login_for_their_registries_only() {
    let all = with(Place::default(), of_copy);
    let login: Value = serde_json::from_str(one(&all, "Secret", "ghcr")["stringData"][".dockerconfigjson"].as_str().unwrap()).unwrap();
    let hosts: Vec<&String> = login["auths"].as_object().unwrap().keys().collect();
    assert_eq!(hosts, ["ghcr.io", "https://index.docker.io/v1/"]);
}

#[test]
fn the_steps_run_in_order_with_what_belongs_to_the_copy() {
    let pod = with(Place { gate: "10.43.0.9".into(), ..Default::default() }, steps_pod);
    let first = pod["spec"]["initContainers"].as_array().unwrap();
    assert_eq!(first.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["prepare", "step-0"]);
    assert_eq!(pod["spec"]["containers"][0]["name"], "step-1");
    assert_eq!(pod["metadata"]["annotations"]["infra-panel/steps"], r#"["Deploy","data"]"#);
    let step = &first[1];
    assert_eq!((&step["workingDir"], &step["command"][2]), (&json!("/work/repo/infra"), &json!("echo $$(date)")));
    let env = step["env"].as_array().unwrap();
    let of = |name: &str| env.iter().filter(|e| e["name"] == name).collect::<Vec<_>>();
    assert_eq!((of("PREVIEW_HOST").len(), &of("PREVIEW_HOST")[0]["value"]), (1, &json!("login.preview.example.com")));
    assert_eq!((of("PREVIEW_SECRET").len(), of("PREVIEW_SECRET")[0].get("value")), (1, None));
    assert_eq!(of("A")[0]["value"], "$$(B)");
    // Kubernetes takes it as a pod.
    serde_json::from_value::<k8s_openapi::api::core::v1::Pod>(pod).unwrap();
}

#[test]
fn the_rule_about_addresses_is_the_same_in_the_file() {
    let file = include_str!("../../../../../deploy/panel-rbac.yaml");
    let there: Vec<Value> = file.split("\n---\n").filter_map(|part| serde_norway::from_str::<Value>(part).ok()).filter(|o| o["metadata"]["name"] == ADDRESSES_RULE).collect();
    assert_eq!(there, addresses_rule());
}

#[test]
fn a_copy_cannot_reach_the_servers_themselves() {
    let all = with(Place { servers: BTreeSet::from(["203.0.113.10".to_string()]), ..Default::default() }, of_copy);
    let closed = &one(&all, "NetworkPolicy", "preview")["spec"]["egress"][2]["to"][0]["ipBlock"]["except"];
    assert!(closed.as_array().unwrap().contains(&json!("203.0.113.10/32")));
    assert!(closed.as_array().unwrap().contains(&json!("10.0.0.0/8")));
}
