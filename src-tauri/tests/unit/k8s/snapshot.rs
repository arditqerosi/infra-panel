use super::*;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> Arc<T> {
    Arc::new(serde_norway::from_str(text).unwrap())
}

fn pod(namespace: &str, name: &str, owner: &str, ready: bool) -> Arc<Pod> {
    let state = if ready { "running: {}" } else { "waiting: { reason: CrashLoopBackOff }" };
    yaml(&format!(
        "metadata: {{ namespace: {namespace}, name: {name}, ownerReferences: [{owner}] }}
spec: {{ nodeName: n1, containers: [{{ name: main, image: app:1, resources: {{ requests: {{ cpu: 100m, memory: 64Mi }} }} }}] }}
status: {{ phase: Running, startTime: 2026-12-01T00:00:00Z, containerStatuses: [{{ name: main, image: app:1, imageID: x, ready: {ready}, restartCount: 2, state: {{ {state} }} }}] }}"
    ))
}

fn owned_by(kind: &str, name: &str) -> String {
    format!("{{ apiVersion: v1, kind: {kind}, name: {name}, uid: x }}")
}

pub(super) fn inputs() -> Inputs {
    let template = "selector: {}, template: { spec: { containers: [{ name: main, image: app:1 }] } }";
    let web = yaml(&format!("metadata: {{ namespace: shop, name: web, creationTimestamp: 2026-12-01T00:00:00Z }}\nspec: {{ replicas: 2, {template} }}\nstatus: {{ readyReplicas: 1, updatedReplicas: 2, availableReplicas: 1 }}"));
    let off = yaml(&format!("metadata: {{ namespace: other, name: off }}\nspec: {{ replicas: 0, {template} }}"));
    let job = |name: &str, status: &str| yaml(&format!("metadata: {{ namespace: shop, name: {name}, ownerReferences: [{}] }}\nspec: {{ {template} }}\nstatus: {{ {status} }}", owned_by("CronJob", "nightly")));
    Inputs {
        deployments: vec![web, off],
        statefulsets: vec![yaml(&format!("metadata: {{ namespace: shop, name: db }}\nspec: {{ serviceName: db, {template} }}\nstatus: {{ replicas: 1, readyReplicas: 1 }}"))],
        daemonsets: vec![yaml(&format!("metadata: {{ namespace: shop, name: agent }}\nspec: {{ {template} }}\nstatus: {{ currentNumberScheduled: 1, desiredNumberScheduled: 1, numberMisscheduled: 0, numberReady: 1 }}"))],
        replicasets: vec![yaml(&format!("metadata: {{ namespace: shop, name: web-1, ownerReferences: [{}] }}\nspec: {{ selector: {{}} }}", owned_by("Deployment", "web")))],
        jobs: vec![
            job("done", "succeeded: 1"),
            job("half", "active: 1"),
            job("broken", "conditions: [{ type: Failed, status: 'True', message: too often }]"),
        ],
        cronjobs: vec![yaml("metadata: { namespace: shop, name: nightly }\nspec: { schedule: '0 3 * * *', suspend: true, jobTemplate: { spec: { template: { spec: { containers: [{ name: main, image: job:1 }] } } } } }")],
        pods: vec![
            pod("shop", "web-1-b", &owned_by("ReplicaSet", "web-1"), true),
            pod("shop", "web-1-a", &owned_by("ReplicaSet", "web-1"), false),
            pod("shop", "db-0", &owned_by("StatefulSet", "db"), true),
            pod("shop", "agent-x", &owned_by("DaemonSet", "agent"), true),
            pod("shop", "lone", "", true),
            pod("other", "orphan", &owned_by("ReplicaSet", "gone"), true),
        ],
        nodes: vec![
            yaml("metadata: { name: n2 }\nspec: { unschedulable: true, taints: [{ key: k, value: v, effect: NoSchedule }] }"),
            yaml("metadata: { name: n1, labels: { node-role.kubernetes.io/control-plane: 'true' } }\nstatus: { capacity: { cpu: '4', memory: 8Gi }, conditions: [{ type: Ready, status: 'True' }, { type: DiskPressure, status: 'True' }] }"),
        ],
        events: vec![
            yaml("metadata: { namespace: shop, name: a }\ninvolvedObject: { kind: Pod, name: web-1-a }\nreason: Old\nlastTimestamp: 2026-12-01T00:00:00Z"),
            yaml("metadata: { namespace: shop, name: b }\ninvolvedObject: { kind: Pod, name: web-1-a }\nreason: New\nlastTimestamp: 2026-12-02T00:00:00Z"),
        ],
        hpas: vec![yaml("metadata: { namespace: shop, name: web }\nspec: { maxReplicas: 5, minReplicas: 2, scaleTargetRef: { kind: Deployment, name: web } }")],
        ..Default::default()
    }
}

#[test]
fn every_kind_becomes_a_workload() {
    let built = build(&inputs(), None, vec!["one error".into()]);
    let told: Vec<_> = built.workloads.iter().map(|w| (w.id.as_str(), w.status.as_str(), w.ready, w.desired, w.instances.len())).collect();
    assert_eq!(
        told,
        [
            ("ReplicaSet/other/gone", "healthy", 1, 1, 1),
            ("Deployment/other/off", "stopped", 0, 0, 0),
            ("DaemonSet/shop/agent", "healthy", 1, 1, 1),
            ("Job/shop/broken", "failed", 0, 1, 0),
            ("StatefulSet/shop/db", "healthy", 1, 1, 1),
            ("Job/shop/done", "completed", 1, 1, 0),
            ("Job/shop/half", "progressing", 0, 1, 0),
            ("Pod/shop/lone", "healthy", 1, 1, 1),
            ("CronJob/shop/nightly", "suspended", 0, 0, 0),
            ("Deployment/shop/web", "degraded", 1, 2, 2),
        ]
    );
    let of = |name: &str| built.workloads.iter().find(|w| w.name == name).unwrap();
    let web = of("web");
    assert_eq!((web.status_detail.as_deref(), web.restarts, web.scalable, web.restartable), (Some("web-1-a: CrashLoopBackOff"), 4, true, true));
    assert_eq!(web.autoscaler.as_ref().unwrap().max, Some(5));
    assert!(!of("agent").scalable && of("agent").restartable);
    assert_eq!(of("done").owner.as_deref(), Some("CronJob/shop/nightly"));
    assert_eq!((built.namespaces.join(","), built.errors.len()), ("other,shop".to_string(), 1));
}

#[test]
fn nodes_events_and_the_chosen_namespaces() {
    let built = build(&inputs(), Some(&["other".to_string()]), vec![]);
    assert_eq!((built.workloads.len(), built.events.len()), (2, 0));
    let [first, second] = built.nodes.as_slice() else { panic!() };
    assert_eq!((first.name.as_str(), first.ready, first.pods, first.cpu_requested_m), ("n1", true, 6, 600), "all pods count for a node");
    assert_eq!((first.roles.join(","), first.pressure.join(",")), ("control-plane".to_string(), "disk".to_string()));
    assert!(!second.schedulable && second.taints == ["k=v: NoSchedule"]);
    let reasons: Vec<String> = build(&inputs(), None, vec![]).events.into_iter().map(|e| e.reason).collect();
    assert_eq!(reasons, ["New", "Old"]);
}
