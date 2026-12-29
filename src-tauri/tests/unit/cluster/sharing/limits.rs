use super::*;

const GIB: i64 = 1024 * MIB;

fn object<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn container(request: Option<&str>, limit: Option<&str>) -> serde_json::Value {
    let of = |amount: Option<&str>| amount.map(|a| json!({ "memory": a }));
    json!({ "name": "c", "resources": { "requests": of(request), "limits": of(limit) } })
}

fn pod(namespace: &str, set: &str, phase: &str, containers: serde_json::Value) -> Pod {
    object(json!({
        "metadata": { "name": format!("{set}-x"), "namespace": namespace, "ownerReferences": [{ "apiVersion": "apps/v1", "kind": "ReplicaSet", "name": set, "uid": "1" }] },
        "spec": { "containers": containers }, "status": { "phase": phase },
    }))
}

fn node(name: &str, memory: &str, taint: Option<&str>) -> Node {
    object(json!({
        "metadata": { "name": name },
        "spec": { "taints": taint.map(|effect| json!([{ "key": "k", "effect": effect }])) },
        "status": { "allocatable": { "memory": memory } },
    }))
}

fn quota(name: &str, hard: serde_json::Value) -> ResourceQuota {
    object(json!({ "metadata": { "name": name, "namespace": "shop" }, "spec": { "hard": hard } }))
}

fn found() -> Found {
    Found {
        namespaces: ["shop", "blog"].map(|n| object(json!({ "metadata": { "name": n } }))).into(),
        quotas: vec![],
        ranges: vec![],
        pods: vec![
            pod("shop", "web-abc", "Running", json!([container(Some("1Gi"), Some("2Gi"))])),
            pod("shop", "worker-abc", "Running", json!([container(Some("512Mi"), None)])),
            pod("shop", "old-abc", "Succeeded", json!([container(Some("9Gi"), None)])),
            pod("blog", "blog-abc", "Running", json!([container(Some("1Gi"), Some("1Gi"))])),
        ],
        claims: vec![object(json!({ "metadata": { "name": "data", "namespace": "shop" }, "spec": { "resources": { "requests": { "storage": "10Gi" } } } }))],
        nodes: vec![node("a", "8Gi", None), node("b", "4Gi", None), node("control", "8Gi", Some("NoSchedule"))],
    }
}

#[test]
fn counts_what_runs_in_a_namespace() {
    let shop = of(&found(), "shop");
    assert_eq!(shop.now, Amounts { kept: Some(GIB + 512 * MIB), most: Some(2 * GIB), pods: Some(2), storage: Some(10 * GIB) });
    assert_eq!(shop.no_limit, ["worker"]);
    assert_eq!(shop.allowed, Amounts::default());
    assert!(shop.exists && shop.own.is_none() && shop.almost_full.is_empty());
    assert!(!of(&found(), "new").exists);
}

#[test]
fn a_bigger_container_that_runs_first_counts_instead() {
    let mut helper = container(Some("200Mi"), None);
    helper["restartPolicy"] = json!("Always");
    let spec: PodSpec = object(json!({ "containers": [container(Some("100Mi"), None)], "initContainers": [helper, container(Some("1Gi"), None)] }));
    assert_eq!(pod_memory(&spec, false), 1224 * MIB);
    let spec: PodSpec = object(json!({ "containers": [container(Some("100Mi"), None)], "initContainers": [container(Some("50Mi"), None)] }));
    assert_eq!(pod_memory(&spec, false), 100 * MIB);
}

#[test]
fn the_strictest_quota_counts_and_ours_is_known() {
    let mut all = found();
    all.quotas = vec![
        quota(NAME, json!({ "requests.memory": "4Gi", "limits.memory": "8Gi" })),
        quota("theirs", json!({ "requests.memory": "1700Mi", "pods": "10" })),
    ];
    let shop = of(&all, "shop");
    assert_eq!(shop.allowed, Amounts { kept: Some(1700 * MIB), most: Some(8 * GIB), pods: Some(10), storage: None });
    assert_eq!(shop.own.unwrap().kept, Some(4 * GIB));
    assert_eq!(shop.others, ["ResourceQuota theirs"]);
    assert_eq!(shop.almost_full, ["memory"]);
}

#[test]
fn a_quota_for_some_pods_only_is_no_limit_for_all() {
    let mut all = found();
    all.quotas = vec![object(json!({ "metadata": { "name": "some", "namespace": "shop" }, "spec": { "hard": { "pods": "1" }, "scopes": ["BestEffort"] } }))];
    let shop = of(&all, "shop");
    assert_eq!((shop.allowed.pods, shop.others.len()), (None, 1));
}

#[test]
fn room_counts_only_servers_that_take_pods() {
    let mut all = found();
    // Without a quota, what a namespace keeps now.
    assert_eq!(capacity(&all), Some(Capacity { total: 12 * GIB, one_off: 4 * GIB, kept: 2 * GIB + 512 * MIB }));
    all.quotas = vec![quota(NAME, json!({ "requests.memory": "4Gi" }))];
    assert_eq!(capacity(&all).unwrap().kept, 5 * GIB);
    // What runs already is not less because the quota is.
    all.quotas = vec![quota(NAME, json!({ "requests.memory": "1Gi" }))];
    assert_eq!(capacity(&all).unwrap().kept, 2 * GIB + 512 * MIB);
    // A pod on a server that is not counted takes nothing from the others.
    all.quotas.clear();
    all.pods[0].spec.as_mut().unwrap().node_name = Some("control".into());
    assert_eq!(capacity(&all).unwrap().kept, GIB + 512 * MIB);
    all.nodes.clear();
    assert_eq!(capacity(&all), None);
}

#[test]
fn names_containers_that_could_not_start_again() {
    // It asks for 512 Mi, and the limit it would get is 256 Mi.
    assert_eq!(of(&found(), "shop").refused, ["worker"]);
    assert_eq!(of(&found(), "blog").refused, Vec::<String>::new());
}

#[test]
fn refuses_limits_that_would_start_nothing() {
    let fine = Amounts { kept: Some(GIB), most: Some(2 * GIB), pods: None, storage: None };
    assert!(check(&fine).is_ok());
    assert!(check(&Amounts { most: None, ..fine }).is_err());
    assert!(check(&Amounts { most: Some(MIB), ..fine }).is_err());
    assert!(check(&Amounts { kept: Some(0), ..fine }).is_err());
    assert!(check(&Amounts { pods: Some(0), ..fine }).is_err());
}

#[test]
fn a_limit_that_was_left_out_is_not_in_the_quota() {
    let quota = quota_object("shop", &Amounts { kept: Some(GIB), most: Some(2 * GIB), pods: Some(5), storage: None });
    assert_eq!(quota["spec"]["hard"], json!({ "requests.memory": "1024Mi", "limits.memory": "2048Mi", "pods": "5" }));
}
