use super::*;
use std::sync::Arc;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

fn pod(name: &str, node: &str, ready: bool) -> Arc<Pod> {
    Arc::new(yaml(&format!(
        "metadata: {{ name: {name}, namespace: shop }}\nspec: {{ nodeName: {node}, containers: [{{ name: postgres }}] }}\nstatus: {{ phase: Running, conditions: [{{ type: Ready, status: '{}' }}], containerStatuses: [{{ name: postgres, ready: true, restartCount: 0, image: a, imageID: a, state: {{ running: {{}} }} }}] }}",
        if ready { "True" } else { "False" }
    )))
}

#[test]
fn only_copies_that_answer_count() {
    let cluster: DynamicObject = yaml(
        "apiVersion: postgresql.cnpg.io/v1\nkind: Cluster\nmetadata: { name: db, namespace: shop }\nspec: { instances: 3, postgresql: { synchronous: { method: any, number: 1 } } }\nstatus: { currentPrimary: db-1, phase: Waiting, instancesStatus: { healthy: [db-1, db-2, db-3], failed: [] } }",
    );
    // The operator may be on the dead server too, and then its status is old.
    let inputs = Inputs { pods: vec![pod("db-1", "a", true), pod("db-2", "b", true), pod("db-3", "c", false)], ..Default::default() };
    let found = postgres(&cluster, &inputs);
    assert_eq!((found.main.as_deref(), found.ready, found.wanted, found.waits), (Some("a"), 2, 3, true));
    assert!(found.survives() && found.state.as_deref() == Some("Waiting"));
    assert!(!postgres(&cluster, &Inputs::default()).survives());
}

#[test]
fn a_volume_has_the_copies_that_were_healthy_and_did_not_fail() {
    let volume: DynamicObject = yaml("apiVersion: longhorn.io/v1beta2\nkind: Volume\nmetadata: { name: v }\nspec: { numberOfReplicas: 3 }\nstatus: { robustness: degraded, kubernetesStatus: { namespace: shop, pvcName: files } }");
    let replica = |node: &str, more: &str| yaml::<DynamicObject>(&format!("apiVersion: longhorn.io/v1beta2\nkind: Replica\nmetadata: {{ name: r-{node} }}\nspec: {{ volumeName: v, nodeID: {node}{more} }}"));
    let all = [replica("a", ", healthyAt: x, failedAt: ''"), replica("b", ", healthyAt: x, failedAt: y"), replica("c", ", healthyAt: ''")];
    let found = longhorn(&volume, &all).unwrap();
    assert_eq!((found.title().as_str(), found.ready, found.wanted, found.survives()), ("shop/files", 1, 3, false));
    let free: DynamicObject = yaml("apiVersion: longhorn.io/v1beta2\nkind: Volume\nmetadata: { name: v }\nspec: {}\nstatus: {}");
    assert!(longhorn(&free, &all).is_none());
}
