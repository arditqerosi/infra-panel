use super::*;

#[test]
fn values_are_quoted_for_compose() {
    let variables = BTreeMap::from([
        ("A".to_string(), "plain".to_string()),
        ("B".to_string(), "it's \"$HOME\" \\ two\nlines".to_string()),
    ]);
    assert_eq!(
        render(&variables),
        "A=\"plain\"\nB=\"it's \\\"\\$HOME\\\" \\\\ two\\nlines\"\n"
    );
}

#[test]
fn names_are_checked() {
    assert!(valid_name("DB_URL2"));
    for bad in ["", "2A", "A-B", "A B", "A;B"] {
        assert!(!valid_name(bad), "{bad}");
    }
}
