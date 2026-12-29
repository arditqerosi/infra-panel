use super::*;

fn settings() -> Settings {
    Settings { domain: "preview.example.com".into(), memory: 8, copies: 5, days: 7, certificate: Certificate::Each, secret: None, added: false }
}

#[test]
fn refuses_settings_that_cannot_work() {
    assert!(settings().check().is_ok());
    for bad in [
        Settings { domain: "https://preview.example.com".into(), ..settings() },
        Settings { domain: "preview".into(), ..settings() },
        Settings { domain: "*.example.com".into(), ..settings() },
        Settings { memory: 0, ..settings() },
        Settings { days: 31, ..settings() },
        Settings { certificate: Certificate::Secret, ..settings() },
        Settings { certificate: Certificate::Secret, secret: Some(String::new()), ..settings() },
    ] {
        assert!(bad.check().is_err(), "{bad:?}");
    }
}

#[test]
fn the_certificates_of_others_stay_in_the_list() {
    let own = [json!({ "secretName": "main" }), json!({ "secretName": "old" })];
    assert_eq!(listed(&own, Some("new"), Some("old")), [json!({ "secretName": "main" }), json!({ "secretName": "new" })]);
    assert_eq!(listed(&own, Some("main"), None), own);
    assert_eq!(listed(&own, None, None), own);
    let odd = [json!({})];
    assert_eq!(listed(&odd, None, None), odd);
}

#[test]
fn sees_when_traefik_would_follow_other_names() {
    let with = |arg: &str| serde_json::from_value::<PodTemplateSpec>(json!({ "spec": { "containers": [{ "name": "traefik", "args": [arg] }] } })).unwrap();
    assert!(allows_external_names(&with("--providers.kubernetesingress.allowExternalNameServices=true")));
    assert!(allows_external_names(&with("--providers.kubernetesingress.allowexternalnameservices")));
    assert!(!allows_external_names(&with("--providers.kubernetesingress.allowExternalNameServices=false")));
    assert!(!allows_external_names(&with("--providers.kubernetesingress")));
}

/// It can be the certificate of production that somebody chose for copies too.
#[test]
fn an_entry_that_was_there_already_is_never_taken_out() {
    let of = |added| Settings { certificate: Certificate::Secret, secret: Some("shop-wildcard".into()), added, ..settings() };
    let list = [json!({ "secretName": "shop-wildcard" })];
    assert!(!adds(&list, &of(false), None));
    assert!(adds(&[], &of(false), None));
    assert!(adds(&list, &of(false), Some(&of(true))), "saved a second time");
    assert!(!adds(&list, &of(true), Some(&of(false))), "the screen does not decide this");
    assert_eq!((of(false).own_entry(), of(true).own_entry()), (None, Some("shop-wildcard")));
    assert!(!adds(&list, &settings(), None));
}
