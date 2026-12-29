use super::*;

fn known(name: &str, version: &str) -> String {
    format!("{REFS}/{name}\u{1f}{version}\u{1f}Mira\u{1f}2026-12-29T10:00:00+01:00\u{1f}Fix: a | b")
}

#[test]
fn lists_only_branches_that_are_still_there() {
    let output = format!("aaa\trefs/heads/login-fix\nbbb\trefs/heads/feature/new-cart\n{NEXT}\n{}\n{}\n{}\n", known("feature/new-cart", "bbb"), known("deleted", "ccc"), known("HEAD", "aaa"));
    let found = parse(&output);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].name.as_str(), found[0].suggested.as_str(), found[0].subject.as_str()), ("feature/new-cart", "feature-new-cart", "Fix: a | b"));
}

#[test]
fn says_what_is_newer_and_what_is_gone() {
    let wanted = [("login-fix", "old"), ("old-menu", "x"), ("forced", "lost")].map(|(a, b)| (a.to_string(), b.to_string()));
    let output = format!("new\trefs/heads/login-fix\nyyy\trefs/heads/forced\n{NEXT}\n2\n?\n?\n");
    let news = parse_news(&output, &wanted);
    assert_eq!(news["login-fix old"], Some(("new".to_string(), Some(2))));
    assert_eq!(news["old-menu x"], None);
    assert_eq!(news["forced lost"], Some(("yyy".to_string(), None)));
}

#[test]
fn half_an_answer_is_not_an_answer() {
    assert!(complete("").is_err());
    assert!(complete("aaa\trefs/heads/login-fix\n").is_err());
    assert_eq!(complete(&format!("a\n{END}\n")), Ok("a\n"));
}
