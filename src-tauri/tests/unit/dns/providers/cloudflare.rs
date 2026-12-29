use super::*;

fn record(record_type: &str, name: &str, data: &str, priority: Option<u32>) -> DnsRecord {
    DnsRecord { id: None, record_type: record_type.into(), name: name.into(), data: data.into(), ttl: None, priority, proxied: None }
}

#[test]
fn names_are_short_here_and_whole_there() {
    for (short, whole) in [("@", "example.com"), ("www", "www.example.com"), ("*.a", "*.a.example.com")] {
        assert_eq!(full_name(short, "example.com"), whole);
        assert_eq!(short_name(whole, "example.com"), short);
    }
    assert_eq!(full_name("www.example.com", "example.com"), "www.example.com");
    assert_eq!(full_name("notexample.com", "example.com"), "notexample.com.example.com");
}

#[test]
fn records_are_sent_the_way_the_api_takes_them() {
    let body = |r| to_api(&r, "example.com").unwrap();
    assert_eq!(
        body(record("A", "www", " 1.2.3.4 ", None)),
        json!({ "type": "A", "name": "www.example.com", "ttl": 1, "content": "1.2.3.4" })
    );
    assert_eq!(body(record("MX", "@", "mail.example.com", Some(5)))["priority"], 5);
    assert_eq!(
        body(record("SRV", "_sip._tcp", "5 5060 sip.example.com", Some(1)))["data"],
        json!({ "priority": 1, "weight": 5, "port": 5060, "target": "sip.example.com" })
    );
    assert_eq!(
        body(record("CAA", "@", "0 issue \"letsencrypt.org\"", None))["data"],
        json!({ "flags": 0, "tag": "issue", "value": "letsencrypt.org" })
    );
    assert!(to_api(&record("SRV", "@", "5060 sip.example.com", None), "example.com").is_err());
    assert!(to_api(&record("CAA", "@", "letsencrypt.org", None), "example.com").is_err());
}

#[test]
fn an_https_record_survives_an_edit() {
    let listed: CfRecord = serde_json::from_value(json!({
        "id": "abc", "type": "HTTPS", "name": "example.com", "content": "1 . alpn=\"h2,h3\"", "ttl": 1
    }))
    .unwrap();
    let shown = from_api(listed, "example.com");
    assert_eq!((shown.priority, shown.data.as_str(), shown.name.as_str()), (Some(1), ". alpn=\"h2,h3\"", "@"));
    assert_eq!(
        to_api(&shown, "example.com").unwrap()["data"],
        json!({ "priority": 1, "target": ".", "value": "alpn=\"h2,h3\"" })
    );
}

#[test]
fn the_proxy_is_only_sent_when_it_is_known_and_the_type_has_one() {
    let sent = |record_type: &str, proxied| to_api(&DnsRecord { proxied, ..record(record_type, "www", "x", None) }, "example.com").unwrap().get("proxied").cloned();
    assert_eq!((sent("A", Some(false)), sent("A", None), sent("TXT", Some(false))), (Some(json!(false)), None, None));
}

#[tokio::test]
async fn replacing_changes_the_first_record_and_deletes_the_others() {
    let (base, asked) = crate::dns::providers::fake_api::serve(|line| {
        let result = match line {
            _ if line.starts_with("GET /zones?") => json!([{ "id": "z1", "name": "example.com", "status": "active" }]),
            _ if line.starts_with("GET /zones/z1/dns_records") => json!([
                { "id": "a1", "type": "A", "name": "staging.example.com", "content": "1.2.3.4", "ttl": 1, "proxied": true },
                { "id": "a2", "type": "A", "name": "staging.example.com", "content": "1.2.3.5", "ttl": 1, "proxied": true },
                { "id": "b1", "type": "A", "name": "example.com", "content": "1.2.3.4", "ttl": 1, "proxied": true },
                { "id": "t1", "type": "TXT", "name": "staging.example.com", "content": "x", "ttl": 1 },
            ]),
            _ => json!({}),
        };
        json!({ "success": true, "result": result })
    })
    .await;
    let driver = CloudflareDriver { base, ..CloudflareDriver::new("token").unwrap() };
    let to = DnsRecord { proxied: Some(false), ..record("A", "staging", "10.8.0.1", None) };
    driver.replace_records("example.com", "A", "staging", vec![to]).await.unwrap();
    // One that is there keeps its id, also when it stands at another place.
    let known = |data| record("A", "staging", data, None);
    let (first, asked_first) = (std::mem::take(&mut *asked.lock().unwrap()), &asked);
    driver.replace_records("example.com", "A", "staging", vec![known("1.2.3.5"), known("1.2.3.4")]).await.unwrap();
    let again: Vec<String> = asked_first.lock().unwrap().iter().map(|(line, body)| format!("{line} {}", body["content"])).collect();
    assert_eq!(again, ["PATCH /zones/z1/dns_records/a2 \"1.2.3.5\"", "PATCH /zones/z1/dns_records/a1 \"1.2.3.4\""]);
    let body = json!({ "type": "A", "name": "staging.example.com", "ttl": 1, "content": "10.8.0.1", "proxied": false });
    assert_eq!(first, [("PATCH /zones/z1/dns_records/a1".to_string(), body), ("DELETE /zones/z1/dns_records/a2".to_string(), Value::Null)]);
}
