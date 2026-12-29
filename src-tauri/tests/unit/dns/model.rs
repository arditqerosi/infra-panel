use super::*;

fn provider() -> DnsProvider {
    DnsProvider { id: "p".into(), name: "Mine".into(), provider: "godaddy".into(), api_key: "key".into(), api_secret: "secret".into(), created_at: String::new() }
}

#[test]
fn an_empty_field_keeps_what_was_saved() {
    let change = |name: &str, api_key: &str, api_secret: &str| {
        let new = provider().changed(UpdateDnsProvider { name: name.into(), api_key: api_key.into(), api_secret: api_secret.into() });
        (new.name, new.api_key, new.api_secret)
    };
    assert_eq!(change("Other", "", " "), ("Other".into(), "key".into(), "secret".into()));
    assert_eq!(change("", "", " new "), ("Mine".into(), "key".into(), "new".into()));
    assert_eq!(change("Mine", "k2", "s2"), ("Mine".into(), "k2".into(), "s2".into()));
}
