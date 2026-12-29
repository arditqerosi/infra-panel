use super::*;
use serde_json::json;

fn saved(name: &str, since: Option<&str>) -> Saved {
    Saved { namespace: "a".into(), name: name.into(), chart: "c".into(), version: "1.0.0".into(), source: None, settings: json!({ "password": "s3cret" }), since: since.map(str::to_string) }
}

#[test]
fn what_was_there_first_is_installed_first() {
    let order = in_order(vec![saved("c", None), saved("b", Some("2026-02-01T10:00:00+02:00")), saved("a", Some("2026-02-01T09:00:00Z")), saved("d", Some("2025-01-01T00:00:00Z"))]);
    assert_eq!(order.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["d", "b", "a", "c"]);
}

#[test]
fn a_locked_file_keeps_everything_and_shows_nothing() {
    let file = File { helm_packages: 1, packages: vec![saved("a", None)] };
    let locked = crate::transfer::lock(&file, "a long passphrase".into()).unwrap();
    assert!(!String::from_utf8_lossy(&locked).contains("s3cret"));
    let read: File = crate::transfer::unlock(&locked, "a long passphrase".into()).unwrap();
    assert_eq!(read.packages, file.packages);
    assert!(crate::transfer::unlock::<File>(&locked, "another passphrase".into()).is_err());
}

#[test]
fn a_package_whose_passwords_are_missing_is_found() {
    assert!(has_placeholder(&json!({ "a": [{ "b": "(hidden)" }] })) && !has_placeholder(&json!({ "a": "(hidden) not" })));
    assert!(wanted("gone", 0).unwrap_err().contains("Open the file again"));
}
