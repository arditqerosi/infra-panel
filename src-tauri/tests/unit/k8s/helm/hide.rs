use super::*;
use serde_json::json;

fn shown(value: Value) -> String {
    settings(value).0.to_string()
}

#[test]
fn hides_by_the_name_of_a_setting() {
    for name in ["password", "adminPassword", "DB_PASS", "api-key", "apiKey", "clientSecret", "license_key", "key", "token", "slackWebhookUrl"] {
        let (value, hidden) = settings(json!({ name: "hunter2" }));
        assert_eq!((&value[name], hidden), (&json!(HIDDEN), 1), "{name}");
    }
    assert!(!shown(json!({ "auth": { "secret": { "a": ["hunter2"], "b": 4711 } } })).contains("hunter2"));
    assert!(!shown(json!({ "pin": 1, "password": 4711 })).contains("4711"));
    assert!(!shown(json!({ "env": [{ "name": "DB_PASSWORD", "value": "hunter2" }] })).contains("hunter2"));
}

#[test]
fn hides_by_the_form_of_a_value() {
    for text in [
        "postgres://shop:hunter2@db/shop",
        "postgres://shop:hun/ter2@db/shop",
        "https://hunter2@example.com/x",
        "--admin-password=hunter2",
        "--token hunter2",
        "user = shop\npassword = hunter2\n",
        "{\"apiKey\": \"hunter2\"}",
        "Authorization: Bearer hunter2",
        "-----BEGIN PRIVATE KEY-----\nhunter2",
        "glpat-hunter2",
        "hunter2hunter2HUNTER2hunter2",
        "0123456789abcdef0123456789abcdef",
    ] {
        let (value, hidden) = settings(json!({ "extra": text }));
        assert_eq!((&value["extra"], hidden), (&json!(HIDDEN), 1), "{text}");
    }
}

#[test]
fn keeps_what_helps_to_understand_a_package() {
    let value = json!({
        "replicaCount": 2,
        "image": { "repository": "ghcr.io/example/shop", "tag": "1.2.3", "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" },
        "auth": { "enabled": true, "existingSecret": "shop-login", "password": "" },
        "createSecret": true,
        "tls": { "secretName": "shop-tls" },
        "env": [{ "name": "DB", "valueFrom": { "secretKeyRef": { "name": "shop-login", "key": "url" } } }, { "name": "MODE", "value": "fast" }],
        "tolerations": [{ "key": "disk", "operator": "Exists" }],
        "affinity": { "topologyKey": "kubernetes.io/hostname" },
        "url": "https://charts.example.com/shop?page=1",
        "args": ["--log-level=info", "--port", "8080"],
    });
    assert_eq!(settings(value.clone()), (value, 0));
}

#[test]
fn a_description_with_a_password_is_hidden_whole() {
    assert_eq!(text("Two copies, so one server may die".into()), "Two copies, so one server may die");
    assert_eq!(text("Upgrade \"web\" failed: context deadline exceeded".into()), "Upgrade \"web\" failed: context deadline exceeded");
    assert_eq!(text("now with password=hunter2".into()), HIDDEN);
}

#[test]
fn names_where_the_passwords_are() {
    let value = json!({ "auth": { "password": "a", "user": "b" }, "env": [{ "name": "X" }, { "name": "DB_PASSWORD", "value": "c" }] });
    assert_eq!(paths(&value), ["auth.password", "env[1].value"]);
}

#[test]
fn hides_a_password_that_follows_its_name() {
    let value = json!({ "args": ["--db-password", "hunter2", "--port", "8080"], "pin": { "token": 12345 } });
    assert_eq!(settings(value.clone()).0["args"], json!(["--db-password", "(hidden)", "--port", "8080"]));
    assert_eq!(values(&value), ["hunter2", "12345"]);
}
