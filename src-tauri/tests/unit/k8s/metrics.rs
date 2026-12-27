use super::*;

#[test]
fn reads_claims_and_leaves_other_volumes_out() {
    let summary = serde_json::json!({
        "node": { "fs": { "usedBytes": 40, "capacityBytes": 100 } },
        "pods": [
            { "volume": [
                { "name": "data", "usedBytes": 9, "capacityBytes": 10, "pvcRef": { "namespace": "shop", "name": "data" } },
                { "name": "folder", "usedBytes": 40, "capacityBytes": 100, "pvcRef": { "namespace": "shop", "name": "folder" } },
                { "name": "tmp", "usedBytes": 1, "capacityBytes": 5 },
            ] },
            {},
        ],
    });
    let (node, volumes) = read_disks(&summary);
    assert_eq!(node, Some((40, 100)));
    assert_eq!(volumes.iter().map(|v| (v.claim.as_str(), v.on_node_disk)).collect::<Vec<_>>(), vec![("data", false), ("folder", true)]);
}
