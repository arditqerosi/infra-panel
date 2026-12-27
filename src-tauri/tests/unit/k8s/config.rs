use super::*;

fn policy(yaml: &str) -> NetworkPolicy {
    serde_norway::from_str(yaml).unwrap()
}

#[test]
fn a_policy_without_rules_denies_everything() {
    let rules = policy_rules(&policy(
        "metadata: { name: default-deny, namespace: platform }\nspec: { podSelector: {}, policyTypes: [Ingress, Egress] }",
    ));
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().all(|r| r.deny_all && r.target == "all pods"));
}

#[test]
fn reads_callers_and_ports() {
    let rules = policy_rules(&policy(
        r#"
metadata: { name: ordering-ingress, namespace: platform }
spec:
  podSelector: { matchLabels: { app: ordering } }
  policyTypes: [Ingress]
  ingress:
    - from:
        - podSelector: { matchLabels: { app: gateway } }
        - namespaceSelector: { matchLabels: { kubernetes.io/metadata.name: monitoring } }
          podSelector: { matchLabels: { app: prometheus } }
      ports:
        - { port: 50053 }
        - { port: metrics, protocol: TCP }
"#,
    ));
    assert_eq!(
        rules,
        vec![PolicyRule {
            namespace: "platform".into(),
            policy: "ordering-ingress".into(),
            target: "app=ordering".into(),
            direction: "ingress".into(),
            peers: vec![
                "app=gateway".into(),
                "app=prometheus in namespace monitoring".into()
            ],
            ports: vec!["TCP/50053".into(), "TCP/metrics".into()],
            deny_all: false,
        }]
    );
}

#[test]
fn an_empty_from_means_anyone() {
    let rules = policy_rules(&policy(
        "metadata: { name: open, namespace: platform }\nspec: { podSelector: { matchLabels: { app: gateway } }, ingress: [ { ports: [ { port: 3000 } ] } ] }",
    ));
    assert_eq!(rules[0].peers, vec!["anyone".to_string()]);
    assert_eq!(rules[0].direction, "ingress");
}
