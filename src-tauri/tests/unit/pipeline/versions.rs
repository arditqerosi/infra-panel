use super::*;

#[test]
fn accepts_shas_tags_and_branches_only() {
    for good in ["c7482c79a1", "v1.4.2", "release/2026-12", "main"] {
        assert!(valid_version(good).is_ok(), "{good}");
    }
    for bad in ["", "-rf", "a b", "a;b", "$(x)", "a..b", "`x`", "a'b", &"x".repeat(129)] {
        assert!(valid_version(bad).is_err(), "{bad}");
    }
}

#[test]
fn reads_the_commit_log() {
    let log = "aaa111\u{1f}aaa\u{1f}feat: one\u{1f}Ann\u{1f}2026-12-22T10:00:00+01:00\nbbb222\u{1f}bbb\u{1f}fix: two | with pipe\u{1f}Bo\u{1f}2026-12-21T09:00:00+01:00\n";
    let versions = parse_commits(log, "bbb222\n");
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].label, "aaa");
    assert!(!versions[0].current);
    assert!(versions[1].current);
    assert_eq!(versions[1].subject, "fix: two | with pipe");
}

#[test]
fn a_tag_is_current_when_it_points_at_head() {
    let refs = "v1.1.0\u{1f}ccc333\u{1f}Release 1.1\u{1f}Ann\u{1f}2026-12-20T10:00:00+01:00\nv1.0.0\u{1f}aaa111\u{1f}Release 1.0\u{1f}Ann\u{1f}2026-12-01T10:00:00+01:00\n";
    let versions = parse_tags(refs, "aaa111");
    assert_eq!(versions[0].id, "v1.1.0");
    assert!(!versions[0].current && versions[1].current);
}
