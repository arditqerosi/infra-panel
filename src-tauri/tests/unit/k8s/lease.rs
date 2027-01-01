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

#[test]
fn only_a_conflict_says_that_someone_took_the_lock() {
    let refusal = |code: u16, message: &str| {
        let status = serde_json::from_value(json!({ "status": "Failure", "code": code, "message": message, "reason": "" })).unwrap();
        refused(kube::Error::Api(Box::new(status)))
    };
    assert_eq!(refusal(409, "already exists"), "Deploy lock was taken by someone else: already exists");
    assert_eq!(refusal(404, "namespaces \"shop\" not found"), "Deploy lock: namespaces \"shop\" not found");
}
