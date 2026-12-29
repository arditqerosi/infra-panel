use super::*;
use serde_json::json;

#[test]
fn hidden_passwords_get_their_value_back() {
    let installed = json!({ "auth": { "password": "s3cret", "user": "me" }, "pin": { "token": 1234 }, "copies": 1 });
    let shown = serde_norway::to_string(&hide::settings(installed.clone()).0).unwrap();
    assert!(!shown.contains("s3cret") && !shown.contains("1234"));
    assert_eq!(complete(&shown, Some(&installed)).unwrap(), installed);

    let edited = complete("auth: { password: new }\ncopies: 2\n", Some(&installed)).unwrap();
    assert_eq!(edited, json!({ "auth": { "password": "new" }, "copies": 2 }), "what was taken out stays out");
    assert_eq!(complete("# nothing\n", None).unwrap(), json!({}));
}

#[test]
fn a_moved_item_keeps_its_own_password() {
    let installed = json!({ "users": [{ "name": "a", "password": "one" }, { "name": "b", "password": "two" }] });
    let moved = "users: [{ name: b, password: (hidden) }, { name: a, password: (hidden) }]";
    let users = complete(moved, Some(&installed)).unwrap();
    assert_eq!((&users["users"][0]["password"], &users["users"][1]["password"]), (&json!("two"), &json!("one")));

    let nameless = json!({ "tokens": ["one", "two"] });
    let error = complete("tokens: [(hidden)]", Some(&nameless)).unwrap_err();
    assert!(error.starts_with("tokens[0] says") && !error.contains("one"), "{error}");
}

#[test]
fn the_placeholder_is_never_installed() {
    for text in ["password: (hidden)", "a: { b: [{ c: (hidden) }] }"] {
        assert!(complete(text, None).unwrap_err().contains("Type the value"));
    }
    assert!(complete("password: (hidden)", Some(&json!({ "password": { "a": 1 } }))).is_err());
    assert!(complete("- a", None).is_err() && complete("a: [", None).is_err());
}
