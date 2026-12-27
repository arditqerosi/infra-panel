use super::*;

fn at(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
}

#[test]
fn the_last_slot_is_never_in_the_future() {
    // 26 December 2026 is a Saturday.
    assert_eq!(last_slot(at("2026-12-26 03:00"), "daily", 3), at("2026-12-26 03:00"));
    assert_eq!(last_slot(at("2026-12-26 02:59"), "daily", 3), at("2026-12-25 03:00"));
    assert_eq!(last_slot(at("2026-12-26 12:00"), "weekly", 3), at("2026-12-21 03:00"));
    assert_eq!(last_slot(at("2026-12-21 02:00"), "weekly", 3), at("2026-12-14 03:00"));
    assert_eq!(last_slot(at("2026-12-21 04:00"), "weekly", 3), at("2026-12-21 03:00"));
}

#[test]
fn a_slot_is_made_up_for_once_and_a_failure_is_tried_again() {
    let now = Utc::now();
    let slot = now - Duration::hours(5);
    let ago = |hours: i64| Some((now - Duration::hours(hours)).to_rfc3339());
    let state = |since, tried_at, done_at| ScheduleState { since: ago(since).unwrap(), tried_at, done_at, error: None };
    assert!(is_due(&state(48, None, None), slot, now));
    assert!(is_due(&state(48, ago(29), ago(29)), slot, now));
    // Set after the time had passed: it starts with the next one.
    assert!(!is_due(&state(1, None, None), slot, now));
    assert!(!is_due(&state(48, ago(4), ago(4)), slot, now));
    // Failed four hours ago, and just now.
    assert!(is_due(&state(48, ago(4), ago(29)), slot, now));
    assert!(!is_due(&state(48, ago(0), ago(29)), slot, now));
}

#[test]
fn only_known_schedules_are_saved() {
    assert!(check(None, 3).is_ok() && check(Some("weekly"), 23).is_ok());
    assert!(check(Some("hourly"), 3).is_err() && check(Some("daily"), 24).is_err());
}
