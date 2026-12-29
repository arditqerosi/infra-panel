use super::*;

#[test]
fn compares_by_number() {
    let mut versions = ["1.9.0", "v1.10.0", "1.2.3", "latest"];
    versions.sort_by(|a, b| newest_first(a, b));
    assert_eq!(versions, ["v1.10.0", "1.9.0", "1.2.3", "latest"]);
    assert!(is_newer("1.9.0", "1.10.0") && !is_newer("1.10.0", "1.9.0") && !is_newer("1.9.0", "v1.9.0"));
    assert!(!is_newer("1.2.3+a", "1.2.3+b"), "the same version, built twice");
    assert!(!is_newer("odd", "1.0.0"), "not known, so nothing is claimed");
}

#[test]
fn leaves_out_test_versions() {
    assert!(is_stable("1.2.3") && is_stable("v1.2.3+build.5"));
    assert!(!is_stable("2.0.0-rc.1") && !is_stable("latest") && !is_stable("1.2"));
}

#[test]
fn a_large_jump_is_where_things_may_break() {
    assert!(is_large_jump("1.18.2", "2.0.0") && is_large_jump("0.4.1", "0.5.0"));
    assert!(!is_large_jump("1.18.2", "1.19.0") && !is_large_jump("0.4.1", "0.4.2"));
}
