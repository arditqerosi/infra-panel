use super::*;

#[test]
fn compares_what_is_used_with_what_is_allowed() {
    let info = quota(
        serde_norway::from_str(
            "metadata: { name: small, namespace: shop }
spec: { hard: { requests.cpu: '1', limits.memory: 2Gi, pods: '10', services.loadbalancers: '0', secrets: '5' } }
status: { used: { requests.cpu: 900m, limits.memory: 512Mi, pods: '12', services.loadbalancers: '0' } }",
        )
        .unwrap(),
    );
    let find = |name: &str| info.uses.iter().find(|u| u.resource == name).unwrap();
    assert_eq!((find("requests.cpu").percent, find("requests.cpu").near_full), (Some(90.0), true));
    assert_eq!((find("limits.memory").percent, find("limits.memory").near_full), (Some(25.0), false));
    assert_eq!(find("pods").percent, Some(120.0), "a quota can be lowered below what is in use");
    assert_eq!((find("services.loadbalancers").percent, find("services.loadbalancers").near_full), (None, false));
    assert_eq!(find("secrets").used, None);
}

#[test]
fn a_limit_range_is_one_row_per_resource() {
    let rows = limits(
        serde_norway::from_str(
            "metadata: { name: defaults, namespace: shop }
spec: { limits: [{ type: Container, default: { cpu: 500m }, defaultRequest: { cpu: 100m }, max: { memory: 1Gi } }] }",
        )
        .unwrap(),
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].default_limit.as_deref(), Some("500m"));
    assert_eq!((rows[1].resource.as_str(), rows[1].max.as_deref()), ("memory", Some("1Gi")));
}
