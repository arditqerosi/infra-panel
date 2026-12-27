use super::*;

#[test]
fn a_change_needs_the_version_it_was_made_from() {
    let changes = Changes::from([("a".to_string(), Some("1".to_string()))]);
    assert!(check("7", &changes).is_ok());
    assert!(check("", &changes).is_err());
    assert!(check("7", &Changes::new()).is_err());
}

#[test]
fn the_log_gets_names_and_no_values() {
    let changes = Changes::from([("a.conf".to_string(), Some("hunter2".to_string())), ("b".to_string(), None)]);
    assert_eq!(changed_keys(&changes), "keys: a.conf, b (removed)");
}
