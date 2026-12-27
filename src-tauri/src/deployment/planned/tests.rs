use super::*;

#[test]
fn a_plan_is_not_made_up_for_hours_later() {
    let at = Utc::now();
    assert_eq!(due(at, at - Duration::seconds(1)), Due::Later);
    assert_eq!(due(at, at + Duration::minutes(14)), Due::Now);
    assert_eq!(due(at, at + Duration::hours(7)), Due::Missed);
}
