use super::*;
use serde_json::json;

#[test]
fn only_types_that_a_program_brought_go_first() {
    let of = |version: &str| is_own_type(&json!({ "apiVersion": version }));
    assert!(of("monitoring.coreos.com/v1") && of("postgresql.cnpg.io/v1"));
    assert!(!of("v1") && !of("apps/v1") && !of("rbac.authorization.k8s.io/v1") && !of("apiextensions.k8s.io/v1"));
}

#[test]
fn says_how_to_let_them_go() {
    let one = json!({ "apiVersion": "monitoring.coreos.com/v1", "kind": "Prometheus", "metadata": { "name": "web" } });
    assert!(explain(&[&one], "shop").contains("kubectl patch Prometheus.monitoring.coreos.com web -n shop "));
}
