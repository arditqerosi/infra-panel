use super::*;

const DOMAIN: &str = "staging.example.com";

fn place() -> InCluster {
    InCluster { cluster_id: "c".into(), namespace: "web".into(), ingress: "blog".into(), way: cluster::Way { target: "10.0.0.5".parse().unwrap(), allow: "10.0.0.9/32".into() } }
}

fn ingress(class: &str, annotations: serde_json::Value) -> Ingress {
    serde_json::from_value(json!({ "metadata": { "name": "blog", "namespace": "web", "annotations": annotations }, "spec": { "ingressClassName": class } })).unwrap()
}

#[test]
fn traefik_gets_the_rule_first_and_keeps_the_others() {
    let place = place();
    let ours = "web-vpn-only@kubernetescrd";
    let plan = plan_ingress(&ingress("traefik", json!({ MIDDLEWARES: "web-gzip@kubernetescrd" })), DOMAIN, None, &place).unwrap();
    assert_eq!((plan.plan.on, plan.new_middleware, plan.value.as_deref()), (false, true, Some("web-vpn-only@kubernetescrd,web-gzip@kubernetescrd")));
    assert_eq!(plan.plan.changes.len(), 2);

    let spec = middleware(&place)["spec"].clone();
    let there = |value: &str| plan_ingress(&ingress("traefik", json!({ MIDDLEWARES: value })), DOMAIN, Some(&spec), &place).unwrap();
    let off = there(&format!("{ours},web-gzip@kubernetescrd"));
    assert_eq!((off.plan.on, off.new_middleware, off.value.as_deref()), (true, false, Some("web-gzip@kubernetescrd")));
    assert_eq!(there(ours).value, None, "the annotation goes away");
    assert!(!there(&format!("web-auth@kubernetescrd,{ours}")).plan.on, "another one would answer before the rule");
    let missing = plan_ingress(&ingress("traefik", json!({ MIDDLEWARES: ours })), DOMAIN, None, &place).unwrap();
    assert_eq!((missing.plan.on, missing.plan.changes.len()), (false, 1), "only the Middleware is missing");
    let open = json!({ "ipAllowList": { "sourceRange": ["0.0.0.0/0"] } });
    assert!(plan_ingress(&ingress("traefik", json!({})), DOMAIN, Some(&open), &place).is_err());
    let away = plan_ingress(&ingress("traefik", json!({ MIDDLEWARES: ours })), DOMAIN, Some(&json!({})), &place).unwrap();
    assert!(away.plan.on && away.value.is_none(), "a broken one can be taken away");
}

#[test]
fn ingress_nginx_never_loses_a_list_of_the_person() {
    let of = |annotations| plan_ingress(&ingress("nginx", annotations), DOMAIN, None, &place());
    assert_eq!(of(json!({})).unwrap().value.as_deref(), Some("10.0.0.9/32"));
    let on = of(json!({ ALLOWED: "10.0.0.9/32" })).unwrap();
    assert!(on.plan.on && on.value.is_none());
    assert!(of(json!({ ALLOWED: "198.51.100.7/32" })).is_err() && of(json!({ ALLOWED_TOO: "198.51.100.7/32" })).is_err());
}

#[test]
fn what_a_tool_writes_is_not_touched() {
    assert!(plan_ingress(&ingress("traefik", json!({ "meta.helm.sh/release-name": "blog" })), DOMAIN, None, &place()).is_err_and(|e| e.contains("Helm")));
    assert!(plan_ingress(&ingress("haproxy", json!({})), DOMAIN, None, &place()).is_err());
}

#[test]
fn other_names_of_the_ingress_are_told() {
    let mut many = ingress("nginx", json!({}));
    many.spec.as_mut().unwrap().rules = serde_json::from_value(json!([{ "host": DOMAIN }, { "host": "www.example.com" }, {}])).unwrap();
    let plan = plan_ingress(&many, DOMAIN, None, &place()).unwrap().plan;
    assert!(plan.notes[0].contains("every name without an Ingress of its own, www.example.com. The change closes"), "{:?}", plan.notes);
}
