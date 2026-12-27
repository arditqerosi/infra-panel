use super::*;

const YAML: &str = "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: web\n  namespace: shop\n  resourceVersion: '7'\nspec:\n  replicas: 1\n";

#[test]
fn an_edit_must_stay_the_same_workload() {
    assert!(parse_edit(YAML, "Deployment", "shop", "web").is_ok());
    assert!(parse_edit(YAML, "Deployment", "shop", "api").is_err());
    assert!(parse_edit(YAML, "Deployment", "other", "web").is_err());
    assert!(parse_edit(YAML, "StatefulSet", "shop", "web").is_err());
    let unversioned = YAML.replace("  resourceVersion: '7'\n", "");
    assert!(parse_edit(&unversioned, "Deployment", "shop", "web").unwrap_err().contains("resourceVersion"));
}
