use super::apps::{App, Scaler};
use super::domains::Domain;
use super::facts::{read, Backups, Facts, Machine};
use super::judge::{judge, Danger, Help, Report, Weakness};
use super::{aside, lines};
use crate::k8s::copying::{Copied, Way};
use crate::k8s::snapshot::Inputs;
use chrono::{Duration, Utc};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

fn machine(name: &str, control: bool) -> Machine {
    Machine { name: name.into(), ready: true, control, etcd: control, k3s: true, open: true, cpu: 4000, memory: 8 << 30, ..Default::default() }
}

fn machines(control: usize, all: usize) -> Vec<Machine> {
    (1..=all).map(|i| machine(&format!("n{i}"), i <= control)).collect()
}

fn app(name: &str, kind: &str, desired: usize, on: &[&str]) -> App {
    let mut app = App { namespace: "shop".into(), name: name.into(), kind: kind.into(), desired, ..Default::default() };
    for node in on {
        *app.on.entry(node.to_string()).or_default() += 1;
    }
    app.selector.insert("app".into(), name.into());
    app
}

fn with_data(mut app: App) -> App {
    for (i, node) in app.on.keys().enumerate() {
        app.local.insert((format!("shop/d-{}-{i}", app.name), node.clone()));
    }
    app
}

fn look(facts: &Facts) -> Report {
    judge(facts, &HashMap::new(), Utc::now())
}

fn weakness<'a>(report: &'a Report, title: &str) -> Option<&'a Weakness> {
    report.weaknesses.iter().find(|w| w.title.contains(title))
}

fn names(report: &Report, title: &str) -> Vec<String> {
    weakness(report, title).map(|w| w.items.iter().map(|i| i.name.clone()).collect()).unwrap_or_default()
}

#[test]
fn one_server_gets_one_sentence() {
    let report = look(&Facts { machines: machines(1, 1), apps: vec![app("a", "Deployment", 1, &["n1"])], ..Default::default() });
    assert_eq!(report.only_server.as_deref(), Some("n1"));
    assert!(report.weaknesses.is_empty() && report.fates.is_empty());
}

#[test]
fn a_copy_of_the_cluster_itself_must_be_fresh() {
    let of = |own_state| look(&Facts { machines: machines(3, 3), own_state, ..Default::default() });
    let days = |n| Some(Some(Utc::now() - Duration::days(n)));
    for state in [Some(None), days(9)] {
        assert_eq!(weakness(&of(state), "copy of the cluster itself").unwrap().danger, Danger::Weaker);
    }
    assert!(of(None).weaknesses.is_empty(), "this app cannot copy it");
    let fresh = of(days(1));
    assert!(fresh.weaknesses.is_empty() && fresh.fine.iter().any(|f| f.contains("24 hours ago")));
}

#[test]
fn control_servers_need_a_majority() {
    let of = |machines: Vec<Machine>| look(&Facts { machines, ..Default::default() });
    for (control, title) in [(1, "Too few"), (2, "Too few"), (4, "An even number")] {
        assert!(weakness(&of(machines(control, 5)), title).is_some(), "{control}");
    }
    for control in [3, 5] {
        assert!(of(machines(control, 5)).weaknesses.is_empty(), "{control}");
    }
    assert!(of(machines(0, 3)).weaknesses.is_empty(), "a provider runs them");
    let outside: Vec<Machine> = machines(2, 3).into_iter().map(|m| Machine { etcd: false, ..m }).collect();
    assert!(of(outside).weaknesses.is_empty(), "the state is in a database outside");
    let report = of(machines(1, 3));
    assert_eq!(report.fates[0].danger, Some(Danger::Stops));
    assert_eq!(report.fates[1].danger, None);
}

#[test]
fn each_app_is_told_once_and_for_the_right_reason() {
    let facts = Facts {
        machines: machines(3, 4),
        apps: vec![
            app("one", "Deployment", 1, &["n1"]),
            app("together", "Deployment", 2, &["n1", "n1"]),
            app("spread", "Deployment", 2, &["n1", "n2"]),
            app("bare", "Pod", 1, &["n2"]),
            app("queue", "StatefulSet", 1, &["n2"]),
            with_data(app("db", "StatefulSet", 1, &["n1"])),
            with_data(app("kafka", "StatefulSet", 2, &["n1", "n2"])),
        ],
        ..Default::default()
    };
    let report = look(&facts);
    assert_eq!(names(&report, "one copy"), ["shop/one", "shop/queue"]);
    assert_eq!(names(&report, "same server"), ["shop/together"]);
    assert_eq!(names(&report, "nothing starts"), ["shop/bare"]);
    assert_eq!(names(&report, "one server only"), ["shop/db"]);
    assert_eq!(names(&report, "Data on several"), ["shop/kafka"]);
    assert!(report.fine[0].contains("shop/spread"));

    let first = &report.fates[0];
    assert_eq!(first.away, ["shop/one", "shop/together"]);
    assert_eq!(first.stays_away, ["shop/db"]);
    assert_eq!(first.weaker, ["shop/spread", "shop/kafka"]);
    assert_eq!(first.data, ["shop/d-db-0", "shop/d-kafka-0"]);
    assert_eq!(first.danger, Some(Danger::Data));
    assert_eq!(report.fates[1].stays_away, ["shop/bare", "shop/queue"]);
    assert_eq!(report.fates[3].danger, None);
}

#[test]
fn without_a_control_server_nothing_comes_back() {
    let report = look(&Facts { machines: machines(1, 2), apps: vec![app("one", "Deployment", 1, &["n1"])], ..Default::default() });
    assert!(report.fates[0].away.is_empty());
    assert_eq!(report.fates[0].stays_away, ["shop/one"]);
}

#[test]
fn a_backup_counts_as_long_as_it_is_fresh() {
    let of = |hours: Option<i64>, schedule: Option<&str>| {
        let newest: BTreeMap<_, _> = hours.map(|h| ("shop.db".to_string(), Utc::now() - Duration::hours(h))).into_iter().collect();
        let backups = Backups { newest, schedule: schedule.map(str::to_string), copied: false };
        !names(&look(&Facts { machines: machines(3, 3), apps: vec![with_data(app("db", "StatefulSet", 1, &["n1"]))], backups, ..Default::default() }), "fresh backup").is_empty()
    };
    assert!(of(None, Some("daily")));
    assert!(!of(Some(5), Some("daily")) && of(Some(30), Some("daily")));
    assert!(!of(Some(30), Some("weekly")) && of(Some(24 * 9), None));
}

#[test]
fn the_name_lookup_gets_as_many_copies_as_servers_up_to_three() {
    let of = |all: usize, on: &[&str]| {
        let mut dns = app("coredns", "Deployment", on.len(), on);
        dns.namespace = "kube-system".into();
        let report = look(&Facts { machines: machines(1, all), names: Some(dns), ..Default::default() });
        weakness(&report, "name lookup").map(|w| w.help.clone())
    };
    let copies = |replicas| Some(Some(Help::Scale { workload_id: "Deployment/kube-system/coredns".into(), replicas }));
    assert_eq!(of(2, &["n1"]), copies(2));
    assert_eq!(of(5, &["n1"]), copies(3));
    assert_eq!(of(3, &["n1", "n2"]), None);
    assert_eq!(of(3, &["n1", "n1", "n1"]), Some(None), "more of them would not help");
}

#[test]
fn a_domain_counts_only_when_every_address_is_the_same_server() {
    let domain = |host: &str, nodes: Option<&[&str]>| Domain { host: host.into(), nodes: nodes.map(|n| n.iter().map(|n| n.to_string()).collect()) };
    let domains = vec![domain("a.example", Some(&["n1"])), domain("b.example", Some(&["n1", "n2"])), domain("c.example", None)];
    let report = look(&Facts { machines: machines(3, 3), domains, ..Default::default() });
    assert_eq!(names(&report, "Domains"), ["a.example"]);
    assert_eq!(report.fates[0].domains, ["a.example"]);
}

#[test]
fn room_is_what_the_others_have_free() {
    let mut all = machines(3, 3);
    all[0].memory_moving = 6 << 30;
    for m in &mut all {
        m.memory_reserved = 6 << 30;
    }
    assert_eq!(names(&look(&Facts { machines: all.clone(), ..Default::default() }), "too small"), ["n1"]);
    all[1].memory_reserved = 1 << 30;
    assert!(names(&look(&Facts { machines: all.clone(), ..Default::default() }), "too small").is_empty());
    all[1].open = false;
    assert_eq!(names(&look(&Facts { machines: all, ..Default::default() }), "too small"), ["n1"]);
}

#[test]
fn what_was_put_aside_is_no_news() {
    let facts = Facts { machines: machines(3, 3), apps: vec![app("one", "Deployment", 1, &["n1"]), app("two", "Deployment", 1, &["n1"])], ..Default::default() };
    let report = judge(&facts, &HashMap::from([("one:Deployment:shop/one".to_string(), "a scheduler".to_string())]), Utc::now());
    assert_eq!(weakness(&report, "one copy").unwrap().items[0].aside.as_deref(), Some("a scheduler"));
    assert_eq!(report.serious().into_keys().collect::<Vec<_>>(), ["one:Deployment:shop/two"]);
}

#[test]
fn the_lines_are_yaml_that_kubernetes_understands() {
    use k8s_openapi::api::apps::v1::Deployment;
    let mut it = app("api", "Deployment", 1, &["n1"]);
    let spec = yaml::<Deployment>(&format!("{}  selector: {{}}\n", lines::copies(&it, true).unwrap())).spec;
    assert_eq!(spec.replicas, Some(2));
    let rule = &spec.template.spec.unwrap().topology_spread_constraints.unwrap()[0];
    assert_eq!(rule.label_selector.as_ref().unwrap().match_labels.as_ref().unwrap()["app"], "api");
    assert_eq!((rule.node_taints_policy.as_deref(), rule.match_label_keys.as_ref().unwrap().len()), (Some("Honor"), 1));

    it.scaler = Some(Scaler::Hpa("api".into()));
    let text = lines::copies(&it, true).unwrap();
    assert!(text.contains("minReplicas: 2") && !text.contains("  replicas"), "the autoscaler would undo it");
    let chart: serde_json::Value = yaml(&lines::traefik());
    let values: serde_json::Value = yaml(chart["spec"]["valuesContent"].as_str().unwrap());
    assert_eq!(values["deployment"]["replicas"], 2);
    assert!(values["topologySpreadConstraints"][0]["labelSelector"]["matchLabels"].is_object());
}

fn pod(namespace: &str, name: &str, owner: &str, node: &str, more: &str) -> String {
    format!("metadata: {{ name: {name}, namespace: {namespace}, labels: {{ k8s-app: {name} }}, ownerReferences: [{owner}] }}\nspec: {{ nodeName: {node}, containers: [{{ name: a, resources: {{ requests: {{ cpu: 100m, memory: 1Gi }} }} }}]{more} }}\nstatus: {{ phase: Running }}")
}

#[test]
fn the_objects_of_a_cluster_become_facts() {
    let owner = |kind: &str, name: &str| format!("{{ apiVersion: v1, kind: {kind}, name: {name}, uid: x, controller: true }}");
    let node = |name: &str, label: &str, spec: &str| {
        Arc::new(yaml(&format!("metadata: {{ name: {name}, labels: {{ kubernetes.io/hostname: {name}-host{label} }} }}\nspec: {spec}\nstatus: {{ allocatable: {{ cpu: '4', memory: 8Gi }}, conditions: [{{ type: Ready, status: 'True' }}], nodeInfo: {{ kubeletVersion: v1.35.5+k3s1, architecture: '', bootID: '', containerRuntimeVersion: '', kernelVersion: '', kubeProxyVersion: '', machineID: '', operatingSystem: '', osImage: '', systemUUID: '' }} }}")))
    };
    let inputs = Inputs {
        nodes: vec![node("n1", ", node-role.kubernetes.io/control-plane: 'true', node-role.kubernetes.io/etcd: 'true'", "{}"), node("n2", "", "{ taints: [{ key: a, effect: NoSchedule }] }")],
        pods: [
            pod("data", "pg-1", &owner("Cluster", "pg"), "n2", ", volumes: [{ name: d, persistentVolumeClaim: { claimName: pg-1 } }]"),
            pod("shop", "agent", &owner("DaemonSet", "agent"), "n1", ""),
            pod("shop", "job", &owner("Job", "job"), "n1", ""),
            pod("shop", "lonely", "", "n1", ""),
            pod("kube-system", "kube-dns", &owner("ReplicaSet", "coredns-1"), "n1", ""),
            pod("kube-system", "door", &owner("ReplicaSet", "door-1"), "n1", ""),
        ]
        .iter()
        .map(|text| Arc::new(yaml(text)))
        .collect(),
        ..Default::default()
    };
    let volume = yaml("metadata: { name: v }\nspec: { claimRef: { namespace: data, name: pg-1 }, nodeAffinity: { required: { nodeSelectorTerms: [{ matchExpressions: [{ key: kubernetes.io/hostname, operator: In, values: [n2-host] }] }] } } }");
    let kept = yaml("metadata: { name: w }\nspec: { claimRef: { namespace: data, name: pg-1 }, nodeAffinity: { required: { nodeSelectorTerms: [{ matchExpressions: [{ key: kubernetes.io/hostname, operator: In, values: [n1-host] }] }] } } }\nstatus: { phase: Released }");
    let service = yaml("metadata: { name: door, namespace: kube-system }\nspec: { type: LoadBalancer, selector: { k8s-app: door }, ports: [{ port: 443 }] }");
    let budget = |name: &str, allowed: i32| yaml(&format!("metadata: {{ name: {name}, namespace: shop }}\nstatus: {{ expectedPods: 2, currentHealthy: 2, desiredHealthy: 2, disruptionsAllowed: {allowed} }}"));
    let facts = read(&inputs, None, Ok(vec![volume, kept]), Ok(vec![service]), Ok(vec![budget("stiff", 0), budget("soft", 1)]), Vec::new());

    let found: Vec<(String, &str)> = facts.apps.iter().map(|a| (a.title(), a.kind.as_str())).collect();
    assert_eq!(found, [("data/pg".to_string(), "Cluster"), ("shop/lonely".to_string(), "Pod")]);
    assert!(facts.apps[0].local.contains(&("data/pg-1".to_string(), "n2".to_string())));
    assert_eq!(facts.names.unwrap().title(), "kube-system/coredns-1");
    assert_eq!(facts.doors[0].title(), "kube-system/door-1");
    assert_eq!(facts.stiff_budgets, [("shop".to_string(), "stiff".to_string())]);
    let [first, second] = facts.machines.as_slice() else { panic!() };
    assert!(first.control && first.etcd && first.open && !second.open);
    assert_eq!((first.memory_reserved, first.memory_moving), (5 << 30, 4 << 30), "the agent does not move");
    assert_eq!((second.memory_reserved, second.memory_moving), (1 << 30, 0), "its data keeps it there");
    let refused = read(&inputs, None, Err("no".into()), Err("no".into()), Err("no".into()), Vec::new());
    assert_eq!(refused.not_known.len(), 3);
}

#[tokio::test]
async fn a_reason_is_kept_until_it_is_taken_back() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("PRAGMA foreign_keys = OFF").execute(&pool).await.unwrap();
    assert!(aside::set(&pool, "c", "k", Some("  ")).await.is_err());
    aside::set(&pool, "c", "k", Some(" old ")).await.unwrap();
    aside::set(&pool, "c", "k", Some("new")).await.unwrap();
    assert_eq!(aside::all(&pool, "c").await.unwrap(), HashMap::from([("k".to_string(), "new".to_string())]));
    aside::set(&pool, "c", "k", None).await.unwrap();
    assert!(aside::all(&pool, "c").await.unwrap().is_empty());
}

fn copied(name: &str, on: &[&str], wanted: usize) -> Copied {
    Copied { way: Way::Postgres, namespace: "shop".into(), name: name.into(), main: None, on: on.iter().map(|n| n.to_string()).collect(), ready: on.len(), wanted, waits: true, state: None }
}

#[test]
fn a_database_that_copies_itself_is_not_lost_with_a_server() {
    let database = || App { copies_itself: true, ..with_data(app("pg", "Cluster", 3, &["n1", "n2", "n3"])) };
    let facts = Facts { machines: machines(3, 3), apps: vec![database()], copied: vec![copied("pg", &["n1", "n2", "n3"], 3)], ..Default::default() };
    let report = look(&facts);
    assert!(weakness(&report, "on one server only").is_none() && weakness(&report, "Data on several servers").is_none());
    assert_eq!(names(&report, "without a fresh backup"), ["shop/pg"], "copies are no backup");
    assert!(report.fates.iter().all(|f| f.data.is_empty() && f.stays_away.is_empty() && f.weaker == ["shop/pg"]));
    assert!(report.fine.iter().any(|f| f.contains("shop/pg on n1, n2, n3")));

    let lagging = Copied { waits: false, ..copied("pg", &["n1", "n2"], 3) };
    let report = look(&Facts { copied: vec![lagging], ..facts });
    assert_eq!(names(&report, "copy missing"), ["shop/pg"]);
    assert!(weakness(&report, "lag behind").unwrap().items[0].lines.as_ref().unwrap().contains("synchronous"));
}

#[test]
fn what_switches_databases_over_is_told_apart() {
    let operator = |on: &[&str]| {
        let mut app = app("operator", "Deployment", 1, on);
        app.labels.insert("app.kubernetes.io/name".into(), "cloudnative-pg".into());
        look(&Facts { machines: machines(3, 3), apps: vec![app], ..Default::default() })
    };
    let alone = operator(&["n1"]);
    assert_eq!(names(&alone, "switches databases"), ["shop/operator"]);
    assert!(weakness(&alone, "Apps with one copy").is_none());
    assert!(operator(&["n1", "n2"]).weaknesses.is_empty());
}

#[test]
fn copies_that_are_not_complete_do_not_count() {
    let owner = "{ apiVersion: postgresql.cnpg.io/v1, kind: Cluster, name: pg, uid: x, controller: true }";
    let claim = |n: &str| format!(", volumes: [{{ name: d, persistentVolumeClaim: {{ claimName: {n} }} }}]");
    let node = |name: &str| Arc::new(yaml(&format!("metadata: {{ name: {name} }}")));
    let inputs = Inputs {
        nodes: vec![node("n1"), node("n2")],
        pods: [pod("shop", "pg-1", owner, "n1", &claim("pg-1")), pod("shop", "pg-2", owner, "n2", &claim("pg-2")), pod("shop", "files", "", "n2", &claim("files"))].iter().map(|t| Arc::new(yaml(t))).collect(),
        ..Default::default()
    };
    let volume = |n: &str, node: &str| yaml(&format!("metadata: {{ name: {n} }}\nspec: {{ claimRef: {{ namespace: shop, name: {n} }}, nodeAffinity: {{ required: {{ nodeSelectorTerms: [{{ matchExpressions: [{{ key: kubernetes.io/hostname, operator: In, values: [{node}] }}] }}] }} }} }}"));
    let budget = yaml(&format!("metadata: {{ name: pg-primary, namespace: shop, ownerReferences: [{owner}] }}\nstatus: {{ expectedPods: 1, currentHealthy: 1, desiredHealthy: 1, disruptionsAllowed: 0 }}"));
    let files = Copied { way: Way::Longhorn, ..copied("files", &["n1"], 2) };
    let facts = read(&inputs, None, Ok(vec![volume("pg-1", "n1"), volume("pg-2", "n2")]), Ok(Vec::new()), Ok(vec![budget]), vec![copied("pg", &["n1"], 2), files]);
    let of = |name: &str| facts.apps.iter().find(|a| a.name == name).unwrap();
    assert!(!of("pg").copies_itself && of("pg").only_on("n1") && of("pg").local.len() == 1);
    assert!(of("files").local.contains(&("shop/files".to_string(), "n1".to_string())), "one copy left is a disk of that server");
    assert!(facts.stiff_budgets.is_empty(), "its operator moves it");
}
