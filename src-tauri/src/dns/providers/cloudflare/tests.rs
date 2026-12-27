use super::*;

fn record(record_type: &str, name: &str, data: &str, priority: Option<u32>) -> DnsRecord {
    DnsRecord { id: None, record_type: record_type.into(), name: name.into(), data: data.into(), ttl: None, priority }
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
