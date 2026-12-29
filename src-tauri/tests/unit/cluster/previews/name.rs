use super::*;

#[test]
fn makes_a_name_from_any_branch() {
    assert_eq!(from_branch("login-fix"), "login-fix");
    assert_eq!(from_branch("feature/New_Cart!"), "feature-new-cart");
    assert_eq!(from_branch("--x--"), "x");
    assert_eq!(from_branch("日本").len(), 5);
}

#[test]
fn long_branches_that_start_alike_stay_apart() {
    let long = "feature/a-very-long-description-of-one-change";
    let (one, two) = (from_branch(&format!("{long}-1")), from_branch(&format!("{long}-2")));
    assert_ne!(one, two);
    for name in [one, two] {
        assert!(name.len() <= 32, "{name}");
        assert!(check(&name).is_ok(), "{name}");
        assert!(namespace(&of_project(&"p".repeat(80)), &name).len() <= 63);
    }
}

#[test]
fn refuses_typed_names_that_are_not_possible() {
    for bad in ["", "Login", "a.b", "-a", "a-", "a--b", "a b", &"a".repeat(33)] {
        assert!(check(bad).is_err(), "{bad}");
    }
}

#[test]
fn puts_the_copy_under_the_address_of_the_cluster_only() {
    let host = |template, name| host(template, "preview.example.com", name);
    assert_eq!(host(None, "login").unwrap(), "login.preview.example.com");
    assert_eq!(host(Some("{name}-shop.preview.example.com"), "login").unwrap(), "login-shop.preview.example.com");
    assert!(host(Some("{name}.example.com"), "login").is_err());
    assert!(host(Some("{name}.shop.preview.example.com"), "login").unwrap_err().contains("too many parts"));
    assert!(host(Some("{name}.evilpreview.example.com"), "login").is_err());
    assert!(host(Some("{name}_x.preview.example.com"), "login").is_err());
}

#[test]
fn compares_a_branch_with_a_pattern() {
    assert!(allowed(None, "anything"));
    assert!(allowed(Some("*"), "a/b"));
    assert!(allowed(Some("feature/*"), "feature/a/b"));
    assert!(!allowed(Some("feature/*"), "fix/a"));
    assert!(allowed(Some("*-try-*x"), "a-try-bx"));
    assert!(!allowed(Some("main"), "main2"));
    assert!(!allowed(Some("ab*ba"), "aba"));
}
