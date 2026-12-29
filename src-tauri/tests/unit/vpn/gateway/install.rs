use super::*;

#[test]
fn a_short_change_and_an_installation_never_run_together() {
    let held = Changing::start("both").unwrap();
    assert!(is_busy("both") && Changing::start("both").is_none());
    assert!(is_changing("both"), "a refused second one must not end the first");
    drop(held);
    assert!(!is_busy("both"));

    assert!(claim("both", false));
    assert!(Changing::start("both").is_none());
    assert!(!is_changing("both"));
    RUNS.release("both");
}
