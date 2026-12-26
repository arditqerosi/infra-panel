//! Read-only views of configuration: Secrets (key names only), ConfigMaps, who may call whom
//! (NetworkPolicies), and what is published (Ingresses, certificates).

use k8s_openapi::api::core::v1::{ConfigMap, Secret};
use k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy, NetworkPolicyPeer, NetworkPolicyPort};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kube::{Api, Client};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct KeyInfo {
    pub name: String,
    pub bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct SecretInfo {
    pub namespace: String,
    pub name: String,
    pub kind: String,
    pub keys: Vec<KeyInfo>,
    pub created_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConfigMapInfo {
    pub namespace: String,
    pub name: String,
    pub keys: Vec<KeyInfo>,
    pub created_at: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct PolicyRule {
    pub namespace: String,
    pub policy: String,
    /// The pods the rule protects.
    pub target: String,
    /// `ingress` (who may call the target) or `egress` (whom the target may call)
    pub direction: String,
    pub peers: Vec<String>,
    pub ports: Vec<String>,
    /// The policy lists this direction and allows nobody.
    pub deny_all: bool,
}

#[derive(Debug, Serialize)]
pub struct IngressInfo {
    pub namespace: String,
    pub name: String,
    pub class: Option<String>,
    pub hosts: Vec<String>,
    pub tls_secrets: Vec<String>,
    pub routes: Vec<String>,
    pub addresses: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CertificateInfo {
    pub namespace: String,
    pub name: String,
    pub dns_names: Vec<String>,
    pub secret: String,
    pub issuer: String,
    pub ready: bool,
    pub not_before: Option<String>,
    pub not_after: Option<String>,
}

fn wanted(namespaces: Option<&[String]>, namespace: &str) -> bool {
    namespaces.is_none_or(|list| list.iter().any(|n| n == namespace))
}

/// Names and sizes only. The values are dropped here and never reach the window.
pub async fn secrets(client: &Client, namespaces: Option<&[String]>) -> Result<Vec<SecretInfo>, String> {
    let list = Api::<Secret>::all(client.clone())
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    let mut out: Vec<SecretInfo> = list
        .items
        .into_iter()
        .filter(|s| wanted(namespaces, s.metadata.namespace.as_deref().unwrap_or("")))
        .map(|secret| {
            let mut keys: Vec<KeyInfo> = secret
                .data
                .unwrap_or_default()
                .into_iter()
                .map(|(name, value)| KeyInfo {
                    name,
                    bytes: value.0.len(),
                })
                .collect();
            keys.sort_by(|a, b| a.name.cmp(&b.name));
            SecretInfo {
                namespace: secret.metadata.namespace.unwrap_or_default(),
                name: secret.metadata.name.unwrap_or_default(),
                kind: secret.type_.unwrap_or_default(),
                keys,
                created_at: secret.metadata.creation_timestamp.map(|t| t.0.to_string()),
            }
        })
        .collect();
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(out)
}

pub async fn configmaps(client: &Client, namespaces: Option<&[String]>) -> Result<Vec<ConfigMapInfo>, String> {
    let list = Api::<ConfigMap>::all(client.clone())
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    let mut out: Vec<ConfigMapInfo> = list
        .items
        .into_iter()
        .filter(|c| wanted(namespaces, c.metadata.namespace.as_deref().unwrap_or("")))
        .map(|map| {
            let mut keys: Vec<KeyInfo> = map
                .data
                .unwrap_or_default()
                .into_iter()
                .map(|(name, value)| KeyInfo {
                    name,
                    bytes: value.len(),
                })
                .collect();
            keys.sort_by(|a, b| a.name.cmp(&b.name));
            ConfigMapInfo {
                namespace: map.metadata.namespace.unwrap_or_default(),
                name: map.metadata.name.unwrap_or_default(),
                keys,
                created_at: map.metadata.creation_timestamp.map(|t| t.0.to_string()),
            }
        })
        .collect();
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(out)
}

pub async fn configmap_value(client: &Client, namespace: &str, name: &str, key: &str) -> Result<String, String> {
    let map = Api::<ConfigMap>::namespaced(client.clone(), namespace)
        .get(name)
        .await
        .map_err(|e| e.to_string())?;
    map.data
        .and_then(|mut data| data.remove(key))
        .ok_or_else(|| format!("{name} has no key {key}"))
}

pub fn selector_text(selector: &LabelSelector) -> String {
    let mut parts: Vec<String> = selector
        .match_labels
        .iter()
        .flatten()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    for expression in selector.match_expressions.iter().flatten() {
        let values = expression.values.clone().unwrap_or_default().join(",");
        parts.push(match expression.operator.as_str() {
            "In" => format!("{} in ({values})", expression.key),
            "NotIn" => format!("{} not in ({values})", expression.key),
            "Exists" => expression.key.clone(),
            "DoesNotExist" => format!("!{}", expression.key),
            other => format!("{} {other} ({values})", expression.key),
        });
    }
    if parts.is_empty() {
        "all pods".to_string()
    } else {
        parts.join(", ")
    }
}

fn peer_text(peer: &NetworkPolicyPeer) -> String {
    if let Some(block) = &peer.ip_block {
        return match block.except.as_ref().filter(|e| !e.is_empty()) {
            Some(except) => format!("{} except {}", block.cidr, except.join(", ")),
            None => block.cidr.clone(),
        };
    }
    match (&peer.namespace_selector, &peer.pod_selector) {
        (Some(namespace), Some(pods)) => {
            format!("{} in namespace {}", selector_text(pods), namespace_text(namespace))
        }
        (Some(namespace), None) => format!("all pods in namespace {}", namespace_text(namespace)),
        (None, Some(pods)) => selector_text(pods),
        (None, None) => "anyone".to_string(),
    }
}

fn namespace_text(selector: &LabelSelector) -> String {
    let name = selector
        .match_labels
        .as_ref()
        .and_then(|labels| labels.get("kubernetes.io/metadata.name"));
    match name {
        Some(name) if selector.match_labels.as_ref().is_some_and(|l| l.len() == 1) => name.clone(),
        _ if selector.match_labels.is_none() && selector.match_expressions.is_none() => "any".to_string(),
        _ => format!("({})", selector_text(selector)),
    }
}

fn ports_text(ports: &Option<Vec<NetworkPolicyPort>>) -> Vec<String> {
    ports
        .iter()
        .flatten()
        .map(|port| {
            let number = match &port.port {
                Some(IntOrString::Int(n)) => n.to_string(),
                Some(IntOrString::String(name)) => name.clone(),
                None => "any".to_string(),
            };
            format!("{}/{number}", port.protocol.as_deref().unwrap_or("TCP"))
        })
        .collect()
}

pub fn policy_rules(policy: &NetworkPolicy) -> Vec<PolicyRule> {
    let namespace = policy.metadata.namespace.clone().unwrap_or_default();
    let name = policy.metadata.name.clone().unwrap_or_default();
    let Some(spec) = &policy.spec else {
        return Vec::new();
    };
    let target = spec
        .pod_selector
        .as_ref()
        .map(selector_text)
        .unwrap_or_else(|| "all pods".to_string());
    let types = spec.policy_types.clone().unwrap_or_else(|| {
        let mut types = vec!["Ingress".to_string()];
        if spec.egress.is_some() {
            types.push("Egress".to_string());
        }
        types
    });
    let rule = |direction: &str, peers: Vec<String>, ports: Vec<String>, deny_all: bool| PolicyRule {
        namespace: namespace.clone(),
        policy: name.clone(),
        target: target.clone(),
        direction: direction.to_string(),
        peers,
        ports,
        deny_all,
    };

    let mut rules = Vec::new();
    if types.iter().any(|t| t == "Ingress") {
        let ingress = spec.ingress.clone().unwrap_or_default();
        if ingress.is_empty() {
            rules.push(rule("ingress", Vec::new(), Vec::new(), true));
        }
        for item in ingress {
            let peers = match item.from.filter(|from| !from.is_empty()) {
                Some(from) => from.iter().map(peer_text).collect(),
                None => vec!["anyone".to_string()],
            };
            rules.push(rule("ingress", peers, ports_text(&item.ports), false));
        }
    }
    if types.iter().any(|t| t == "Egress") {
        let egress = spec.egress.clone().unwrap_or_default();
        if egress.is_empty() {
            rules.push(rule("egress", Vec::new(), Vec::new(), true));
        }
        for item in egress {
            let peers = match item.to.filter(|to| !to.is_empty()) {
                Some(to) => to.iter().map(peer_text).collect(),
                None => vec!["anyone".to_string()],
            };
            rules.push(rule("egress", peers, ports_text(&item.ports), false));
        }
    }
    rules
}

pub async fn network_policies(client: &Client, namespaces: Option<&[String]>) -> Result<Vec<PolicyRule>, String> {
    let list = Api::<NetworkPolicy>::all(client.clone())
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    let mut rules: Vec<PolicyRule> = list
        .items
        .iter()
        .filter(|p| wanted(namespaces, p.metadata.namespace.as_deref().unwrap_or("")))
        .flat_map(policy_rules)
        .collect();
    rules.sort_by(|a, b| {
        (&a.namespace, &a.target, &a.direction, &a.policy).cmp(&(&b.namespace, &b.target, &b.direction, &b.policy))
    });
    Ok(rules)
}

pub async fn ingresses(client: &Client, namespaces: Option<&[String]>) -> Result<Vec<IngressInfo>, String> {
    let list = Api::<Ingress>::all(client.clone())
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    let mut out: Vec<IngressInfo> = list
        .items
        .into_iter()
        .filter(|i| wanted(namespaces, i.metadata.namespace.as_deref().unwrap_or("")))
        .map(|ingress| {
            let spec = ingress.spec.unwrap_or_default();
            let mut hosts = Vec::new();
            let mut routes = Vec::new();
            for rule in spec.rules.unwrap_or_default() {
                let host = rule.host.unwrap_or_else(|| "*".to_string());
                if !hosts.contains(&host) {
                    hosts.push(host.clone());
                }
                for path in rule.http.map(|h| h.paths).unwrap_or_default() {
                    let backend = path
                        .backend
                        .service
                        .map(|s| {
                            let port = s
                                .port
                                .and_then(|p| p.number.map(|n| n.to_string()).or(p.name))
                                .unwrap_or_default();
                            format!("{}:{port}", s.name)
                        })
                        .unwrap_or_else(|| "?".to_string());
                    routes.push(format!(
                        "{host}{} → {backend}",
                        path.path.unwrap_or_else(|| "/".to_string())
                    ));
                }
            }
            IngressInfo {
                namespace: ingress.metadata.namespace.unwrap_or_default(),
                name: ingress.metadata.name.unwrap_or_default(),
                class: spec.ingress_class_name,
                hosts,
                tls_secrets: spec
                    .tls
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|t| t.secret_name)
                    .collect(),
                routes,
                addresses: ingress
                    .status
                    .and_then(|s| s.load_balancer)
                    .and_then(|lb| lb.ingress)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|i| i.ip.or(i.hostname))
                    .collect(),
            }
        })
        .collect();
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(out)
}

/// cert-manager certificates. An empty list when cert-manager is not installed.
pub async fn certificates(client: &Client, namespaces: Option<&[String]>) -> Result<Vec<CertificateInfo>, String> {
    let installed = client
        .list_api_group_resources("cert-manager.io/v1")
        .await
        .is_ok_and(|list| list.resources.iter().any(|r| r.name == "certificates"));
    if !installed {
        return Ok(Vec::new());
    }
    let resource = ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("cert-manager.io", "v1", "Certificate"),
        "certificates",
    );
    let list = Api::<DynamicObject>::all_with(client.clone(), &resource)
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    Ok(list
        .items
        .into_iter()
        .filter(|c| wanted(namespaces, c.metadata.namespace.as_deref().unwrap_or("")))
        .map(|certificate| {
            let spec = &certificate.data["spec"];
            let status = &certificate.data["status"];
            CertificateInfo {
                dns_names: spec["dnsNames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
                secret: spec["secretName"].as_str().unwrap_or_default().to_string(),
                issuer: spec["issuerRef"]["name"].as_str().unwrap_or_default().to_string(),
                ready: status["conditions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|c| c["type"] == "Ready" && c["status"] == "True"),
                not_before: status["notBefore"].as_str().map(str::to_string),
                not_after: status["notAfter"].as_str().map(str::to_string),
                namespace: certificate.metadata.namespace.unwrap_or_default(),
                name: certificate.metadata.name.unwrap_or_default(),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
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
}
