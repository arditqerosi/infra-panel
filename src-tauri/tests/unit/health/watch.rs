use super::*;
use crate::runtime::model::{NodeInfo, NodeUsage, VolumeUsage};

fn seen(ready: bool, pressure: &[&str], disk: i64, errors: &[&str]) -> Seen {
    Seen {
        snapshot: Snapshot {
            nodes: vec![NodeInfo {
                name: "prod-1".into(),
                ready,
                pressure: pressure.iter().map(|p| p.to_string()).collect(),
                ..Default::default()
            }],
            errors: errors.iter().map(|e| e.to_string()).collect(),
            ..Default::default()
        },
        metrics: Some(MetricsSnapshot {
            nodes: vec![NodeUsage {
                name: "prod-1".into(),
                disk_used: Some(disk),
                disk_capacity: Some(100),
                ..Default::default()
            }],
            ..Default::default()
        }),
        alerts: None,
    }
}

#[test]
fn a_loss_is_told_once_and_so_is_the_return() {
    let mut memory = Memory::default();
    assert_eq!(memory.missed("x"), None, "a short loss");
    assert_eq!(memory.answered(), None);
    assert_eq!(memory.missed("x"), None);
    assert!(memory.missed("x").is_some_and(|text| text.contains("does not answer")));
    assert_eq!(memory.missed("x"), None);
    assert!(memory.answered().is_some());
    assert_eq!(memory.answered(), None);
}

#[test]
fn nodes_in_trouble_are_problems() {
    let mut memory = Memory::default();
    let mut texts = |seen| memory.problems(&seen, &Limits::default()).into_values().collect::<Vec<_>>();
    assert!(texts(seen(true, &[], 40, &[])).is_empty());
    assert_eq!(texts(seen(false, &[], 40, &[])), vec!["Node prod-1 is not ready"]);
    assert_eq!(texts(seen(true, &["disk"], 40, &[])), vec!["Node prod-1 is short of disk"]);
    assert_eq!(texts(seen(true, &[], 95, &[])), vec!["Node prod-1: Disk is 95% full"]);
    assert_eq!(texts(seen(true, &[], 88, &[])).len(), 1, "still near the limit");
    assert_eq!(texts(seen(true, &[], 40, &["pods: Unauthorized", "nodes: Unauthorized"])).len(), 1, "one message");
    assert!(texts(seen(true, &[], 40, &["nodes is forbidden: User"])).is_empty(), "a right that was not given");
}

#[test]
fn a_failed_measurement_does_not_clear_a_full_disk() {
    let mut memory = Memory::default();
    assert_eq!(memory.problems(&seen(true, &[], 95, &[]), &Limits::default()).len(), 1);
    let mut unmeasured = seen(true, &[], 40, &[]);
    unmeasured.metrics = Some(MetricsSnapshot { error: Some("timed out".into()), ..Default::default() });
    assert_eq!(memory.problems(&unmeasured, &Limits::default()).len(), 1);
    assert!(memory.problems(&seen(true, &[], 40, &[]), &Limits::default()).is_empty());
}

#[test]
fn a_full_volume_stays_told_while_its_pod_restarts() {
    let mut memory = Memory::default();
    let with = |used: Option<i64>| {
        let mut seen = seen(true, &[], 40, &[]);
        seen.metrics.as_mut().unwrap().volumes = used
            .map(|used| VolumeUsage { namespace: "shop".into(), claim: "data".into(), used, capacity: 100, on_node_disk: false })
            .into_iter()
            .collect();
        seen
    };
    let mut texts = |used: Option<i64>| memory.problems(&with(used), &Limits::default()).into_values().collect::<Vec<_>>();
    assert!(texts(Some(80)).is_empty());
    assert_eq!(texts(Some(95)), vec!["Volume shop/data is 95% full"]);
    assert_eq!(texts(None).len(), 1, "not measured");
    assert_eq!(texts(Some(88)).len(), 1, "near the limit");
    assert!(texts(Some(50)).is_empty());
    texts(Some(95));
    assert!((0..40).map(|_| texts(None).len()).last() == Some(0), "gone for good");
}

#[test]
fn what_would_stop_is_told_once_even_when_it_is_not_seen_for_a_while() {
    let of = |keys: &[&str]| -> BTreeMap<String, String> { keys.iter().map(|k| (k.to_string(), k.to_string())).collect() };
    let mut outage = Outage::default();
    assert!(outage.news(of(&["a"])).is_empty(), "known from before");
    assert!(outage.news(of(&["a", "b"])).is_empty(), "it can be a rollout");
    assert_eq!(outage.news(of(&["a", "b"])), ["b"]);
    assert!(outage.news(of(&[])).is_empty());
    assert!(outage.news(of(&["a", "b"])).is_empty() && outage.news(of(&["a", "b"])).is_empty());
    for _ in 0..=OUTAGE_UNSEEN {
        outage.news(of(&["a"]));
    }
    outage.news(of(&["a", "b"]));
    assert_eq!(outage.news(of(&["a", "b"])), ["b"], "it was better in between");
}
