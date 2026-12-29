use super::*;
use serde_json::{json, Value};

#[tokio::test]
async fn replacing_sends_all_records_of_a_name_at_once() {
    let (base, asked) = crate::dns::providers::fake_api::serve(|_| json!({})).await;
    let driver = GoDaddyDriver { base, ..GoDaddyDriver::new("key", "secret").unwrap() };
    let record = |data: &str| DnsRecord { id: None, record_type: "A".into(), name: "staging".into(), data: data.into(), ttl: Some(600), priority: None, proxied: None };
    driver.replace_records("example.com", "A", "staging", vec![record("1.2.3.4"), record("1.2.3.5")]).await.unwrap();
    driver.replace_records("example.com", "AAAA", "staging", vec![]).await.unwrap();
    let sent = |data: &str| json!({ "type": "A", "name": "staging", "data": data, "ttl": 600 });
    assert_eq!(
        *asked.lock().unwrap(),
        [
            ("PUT /v1/domains/example.com/records/A/staging".to_string(), json!([sent("1.2.3.4"), sent("1.2.3.5")])),
            ("DELETE /v1/domains/example.com/records/AAAA/staging".to_string(), Value::Null),
        ]
    );
}

fn listed(record_type: &str, name: &str, data: &str) -> DnsRecord {
    DnsRecord { id: None, record_type: record_type.into(), name: name.into(), data: data.into(), ttl: Some(600), priority: None, proxied: None }
}

/// Two A records of `@`, one of `www`, and two SRV records with fields that the app does not show.
async fn zone() -> (GoDaddyDriver, crate::dns::providers::fake_api::Asked) {
    let (base, asked) = crate::dns::providers::fake_api::serve(|line| {
        if !line.starts_with("GET") {
            return json!({});
        }
        json!([
            { "type": "A", "name": "@", "data": "1.1.1.1", "ttl": 600 },
            { "type": "A", "name": "@", "data": "2.2.2.2", "ttl": 600 },
            { "type": "A", "name": "www", "data": "1.1.1.1", "ttl": 600 },
            { "type": "SRV", "name": "@", "data": "a.example.com", "ttl": 600, "priority": 1, "port": 5060, "service": "_sip" },
            { "type": "SRV", "name": "@", "data": "b.example.com", "ttl": 600, "priority": 2, "port": 5061, "service": "_sip" },
        ])
    })
    .await;
    (GoDaddyDriver { base, ..GoDaddyDriver::new("key", "secret").unwrap() }, asked)
}

#[tokio::test]
async fn deleting_one_record_keeps_the_others_of_its_name() {
    let (driver, asked) = zone().await;
    driver.delete_record("example.com", &listed("A", "@", "1.1.1.1")).await.unwrap();
    driver.delete_record("example.com", &listed("A", "www", "1.1.1.1")).await.unwrap();
    driver.delete_record("example.com", &DnsRecord { priority: Some(1), ..listed("SRV", "@", "a.example.com") }).await.unwrap();
    assert_eq!(
        *asked.lock().unwrap(),
        [
            ("PUT /v1/domains/example.com/records/A/@".to_string(), json!([{ "type": "A", "name": "@", "data": "2.2.2.2", "ttl": 600 }])),
            ("DELETE /v1/domains/example.com/records/A/www".to_string(), Value::Null),
            (
                "PUT /v1/domains/example.com/records/SRV/@".to_string(),
                json!([{ "type": "SRV", "name": "@", "data": "b.example.com", "ttl": 600, "priority": 2, "port": 5061, "service": "_sip" }])
            ),
        ]
    );
}

#[tokio::test]
async fn editing_one_record_keeps_the_others_of_its_name() {
    let (driver, asked) = zone().await;
    driver.update_record("example.com", &listed("A", "@", "1.1.1.1"), listed("A", "@", "3.3.3.3")).await.unwrap();
    driver.update_record("example.com", &listed("A", "@", "1.1.1.1"), listed("A", "api", "1.1.1.1")).await.unwrap();
    let a = |name: &str, data: &str| json!({ "type": "A", "name": name, "data": data, "ttl": 600 });
    assert_eq!(
        *asked.lock().unwrap(),
        [
            ("PUT /v1/domains/example.com/records/A/@".to_string(), json!([a("@", "3.3.3.3"), a("@", "2.2.2.2")])),
            ("PATCH /v1/domains/example.com/records".to_string(), json!([a("api", "1.1.1.1")])),
            ("PUT /v1/domains/example.com/records/A/@".to_string(), json!([a("@", "2.2.2.2")])),
        ]
    );
}

#[tokio::test]
async fn a_record_that_changed_meanwhile_is_left_alone() {
    let (driver, asked) = zone().await;
    assert!(driver.delete_record("example.com", &listed("A", "@", "9.9.9.9")).await.is_err());
    assert!(driver.update_record("example.com", &listed("A", "@", "9.9.9.9"), listed("A", "@", "3.3.3.3")).await.is_err());
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_key_that_cannot_be_sent_is_an_error() {
    for (key, secret) in [("k\ney", "secret"), ("key", "sec\nret"), ("", "secret"), ("key", "")] {
        let error = GoDaddyDriver::new(key, secret).err().unwrap();
        assert!(!error.contains("ret:") && !error.contains("sec\n"), "{error}");
    }
}

#[tokio::test]
async fn records_that_only_differ_in_what_is_not_shown_are_left_alone() {
    let (base, asked) = crate::dns::providers::fake_api::serve(|_| {
        json!([
            { "type": "SRV", "name": "@", "data": "mail.example.com", "ttl": 600, "priority": 0, "port": 993, "service": "_imaps" },
            { "type": "SRV", "name": "@", "data": "mail.example.com", "ttl": 600, "priority": 0, "port": 587, "service": "_submission" },
        ])
    })
    .await;
    let driver = GoDaddyDriver { base, ..GoDaddyDriver::new("key", "secret").unwrap() };
    let record = DnsRecord { priority: Some(0), ..listed("SRV", "@", "mail.example.com") };
    let error = driver.delete_record("example.com", &record).await.unwrap_err();
    assert!(error.contains("look the same"), "{error}");
    assert!(driver.update_record("example.com", &record, listed("SRV", "@", "new.example.com")).await.is_err());
    assert!(asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_renamed_record_takes_along_what_is_not_shown() {
    let (driver, asked) = zone().await;
    let old = DnsRecord { priority: Some(1), ..listed("SRV", "@", "a.example.com") };
    driver.update_record("example.com", &old, DnsRecord { name: "voice".into(), ..old.clone() }).await.unwrap();
    assert_eq!(
        asked.lock().unwrap()[0],
        (
            "PATCH /v1/domains/example.com/records".to_string(),
            json!([{ "type": "SRV", "name": "voice", "data": "a.example.com", "ttl": 600, "priority": 1, "port": 5060, "service": "_sip" }])
        )
    );
}
