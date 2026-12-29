use super::*;
use serde_json::{json, Value};

#[tokio::test]
async fn replacing_sends_all_records_of_a_name_at_once() {
    let (base, asked) = crate::dns::providers::fake_api::serve(|_| json!({})).await;
    let driver = GoDaddyDriver { base, ..GoDaddyDriver::new("key", "secret") };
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
