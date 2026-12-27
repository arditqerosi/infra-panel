use super::*;

fn line(service: &str, state: &str, exit: u32, health: &str, restarts: u32, policy: &str) -> String {
    format!("{service}\tshop-{service}\tsha256:{service}\t{state}\t{exit}\t{health}\t{restarts}\t{policy}\n")
}

fn one(state: &str, exit: u32, health: &str, restarts: u32, policy: &str) -> Container {
    parse(&line("web", state, exit, health, restarts, policy)).remove(0)
}

#[test]
fn tells_broken_from_still_starting() {
    for (container, is_broken, is_pending) in [
        (one("running", 0, "", 0, "always"), false, false),
        (one("running", 0, "healthy", 1, "always"), false, false),
        (one("running", 0, "starting", 0, "always"), false, true),
        (one("running", 0, "unhealthy", 0, "always"), true, false),
        // A migration that ran and ended.
        (one("exited", 0, "", 0, "no"), false, false),
        (one("exited", 1, "", 0, "no"), true, true),
        (one("restarting", 1, "", 1, "always"), false, true),
        (one("restarting", 1, "", 3, "always"), true, true),
    ] {
        assert_eq!((broken(&container).is_some(), pending(&container)), (is_broken, is_pending), "{container:?}");
    }
}

#[test]
fn remembers_what_ran_before() {
    let commit = "a".repeat(40);
    let output = format!(
        "{commit}\n{}{}pinned\tnginx@sha256:1\tsha256:1\trunning\t0\t\t0\tno\n",
        line("web", "running", 0, "", 0, "no"),
        line("old", "exited", 1, "", 0, "no")
    );
    let before = Before::read(&output);
    assert_eq!(before.commit, Some(commit));
    assert_eq!(before.images.len(), 2);
    assert_eq!(before.troubled, BTreeSet::from(["old".to_string()]));
    assert!(Before::read("none\n").is_first());
}
