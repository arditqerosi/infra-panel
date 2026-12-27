use super::*;

fn lease(holder: &str, renewed_seconds_ago: i64, now: Timestamp) -> Lease {
    let renewed = Timestamp::from_second(now.as_second() - renewed_seconds_ago).unwrap();
    Lease {
        metadata: ObjectMeta::default(),
        spec: Some(LeaseSpec {
            holder_identity: Some(holder.to_string()),
            lease_duration_seconds: Some(TTL_SECONDS),
            acquire_time: Some(MicroTime(renewed)),
            renew_time: Some(MicroTime(renewed)),
            ..Default::default()
        }),
    }
}

#[test]
fn a_fresh_lease_is_held() {
    let now = Timestamp::now();
    let lock = describe(&lease("ci", 10, now), now).unwrap();
    assert_eq!(lock.holder, "ci");
    assert!(!lock.expired);
}

#[test]
fn a_lease_nobody_renews_runs_out() {
    let now = Timestamp::now();
    assert!(describe(&lease("ci", 600, now), now).unwrap().expired);
}

#[test]
fn a_lease_without_holder_is_free() {
    let now = Timestamp::now();
    assert_eq!(describe(&lease("", 10, now), now), None);
}
