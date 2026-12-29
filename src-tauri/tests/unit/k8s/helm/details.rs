use super::*;
use crate::k8s::helm::tests::{encode, RECORD};

fn secret(record: &str) -> Secret {
    let data = [("release".to_string(), k8s_openapi::ByteString(encode(record).into_bytes()))];
    Secret { data: Some(data.into()), ..Default::default() }
}

#[test]
fn shows_own_settings_without_passwords() {
    let (text, hidden) = settings(Some(&secret(RECORD))).unwrap();
    assert_eq!((text.as_deref(), hidden), (Some("password: (hidden)\nreplicas: 2\n"), 1));
    for none in [r#"{"config":{}}"#, r#"{"config":null}"#, "{}"] {
        assert_eq!(settings(Some(&secret(none))).unwrap(), (None, 0));
    }
    assert!(settings(None).is_err());
}

#[test]
fn versions_of_one_release_newest_first() {
    let named = |name: &str| ObjectMeta { name: Some(name.to_string()), ..Default::default() };
    let secrets = ["sh.helm.release.v1.web.v9", "sh.helm.release.v1.web-2.v11", "sh.helm.release.v1.web.v10"].map(named);
    let found: Vec<i64> = latest_first(&secrets, "web").iter().map(|(_, release)| release.revision).collect();
    assert_eq!(found, [10, 9]);
}
