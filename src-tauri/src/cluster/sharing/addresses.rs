//! Web addresses that two projects want, or that nobody named. Only Ingress objects: a program's
//! own kind, like Traefik's IngressRoute, is not looked at.

use k8s_openapi::api::networking::v1::Ingress;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AddressProblem {
    pub namespaces: Vec<String>,
    pub text: String,
}

/// Class, host and path, of every rule. An empty host answers for all of them.
fn routes(ingress: &Ingress) -> Vec<(String, String, String)> {
    let Some(spec) = &ingress.spec else { return Vec::new() };
    let class = spec.ingress_class_name.clone().unwrap_or_default();
    let mut out = Vec::new();
    if spec.default_backend.is_some() {
        out.push((class.clone(), String::new(), "/".to_string()));
    }
    for rule in spec.rules.iter().flatten() {
        let host = rule.host.clone().unwrap_or_default().to_lowercase();
        for path in rule.http.iter().flat_map(|http| &http.paths) {
            let path = path.path.as_deref().map(|p| p.trim_end_matches('/')).filter(|p| !p.is_empty()).unwrap_or("/");
            out.push((class.clone(), host.clone(), path.to_string()));
        }
    }
    out
}

pub fn problems(ingresses: &[Ingress]) -> Vec<AddressProblem> {
    let mut wanted: BTreeMap<(String, String, String), BTreeSet<String>> = BTreeMap::new();
    let mut open: BTreeSet<(String, String)> = BTreeSet::new();
    for ingress in ingresses {
        let namespace = ingress.metadata.namespace.clone().unwrap_or_default();
        for route in routes(ingress) {
            if route.1.is_empty() {
                open.insert((namespace.clone(), ingress.metadata.name.clone().unwrap_or_default()));
            }
            wanted.entry(route).or_default().insert(namespace.clone());
        }
    }
    let twice = wanted.into_iter().filter(|(_, namespaces)| namespaces.len() > 1).map(|((_, host, path), namespaces)| {
        let host = if host.is_empty() { "every address" } else { &host };
        let path = if path == "/" { String::new() } else { path };
        let namespaces: Vec<String> = namespaces.into_iter().collect();
        AddressProblem {
            text: format!("{} want the same address: {host}{path}. Visitors reach only one of them.", namespaces.join(" and ")),
            namespaces,
        }
    });
    let open = open.into_iter().map(|(namespace, name)| AddressProblem {
        text: format!("{namespace}/{name} names no host, so it answers for every address that no other project named."),
        namespaces: vec![namespace],
    });
    twice.chain(open).collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster/sharing/addresses.rs"]
mod tests;
