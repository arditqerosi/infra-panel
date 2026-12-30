use super::*;
use crate::dns::providers::fake_api::{serve, Asked, STATUS};

const RECORDS: &str = "/dns/records/example.com";

fn record(record_type: &str, name: &str, data: &str, priority: Option<u32>) -> DnsRecord {
    DnsRecord { id: None, record_type: record_type.into(), name: name.into(), data: data.into(), ttl: Some(600), priority, proxied: None }
}

async fn driver(answer: fn(&str) -> Value) -> (SpaceshipDriver, Asked) {
    let (base, asked) = serve(answer).await;
    (SpaceshipDriver { base, ..SpaceshipDriver::new("key", "secret").unwrap() }, asked)
}

fn zone() -> Value {
    let custom = json!({ "type": "custom" });
    json!({ "total": 5, "items": [
        { "type": "A", "name": "@", "address": "1.1.1.1", "ttl": 600, "group": custom },
        { "type": "A", "name": "@", "address": "2.2.2.2", "ttl": 600, "group": custom },
        { "type": "CNAME", "name": "www", "cname": "old.example.net", "ttl": 600, "group": custom },
        { "type": "MX", "name": "@", "exchange": "mx.example.net", "preference": 5, "ttl": 600, "group": { "type": "product" } },
        { "type": "TLSA", "name": "@", "port": "_443", "ttl": 600, "group": custom },
    ]})
}

async fn with_zone() -> (SpaceshipDriver, Asked) {
    driver(|line| if line.starts_with("GET") { zone() } else { json!({}) }).await
}

fn put(items: Value) -> (String, Value) {
    (format!("PUT {RECORDS}"), json!({ "force": false, "items": items }))
}

fn delete(items: Value) -> (String, Value) {
    (format!("DELETE {RECORDS}"), items)
}

#[test]
fn every_type_survives_an_edit() {
    for fields in [
        json!({ "type": "A", "name": "@", "address": "1.2.3.4", "ttl": 600 }),
        json!({ "type": "AAAA", "name": "www", "address": "2001:db8::1", "ttl": 600 }),
        json!({ "type": "ALIAS", "name": "@", "aliasName": "app.example.net", "ttl": 600 }),
        json!({ "type": "CNAME", "name": "*.a", "cname": "app.example.net", "ttl": 600 }),
        json!({ "type": "NS", "name": "sub", "nameserver": "ns1.example.net", "ttl": 600 }),
        json!({ "type": "TXT", "name": "@", "value": "v=spf1 include:Example.net  -all", "ttl": 600 }),
        json!({ "type": "MX", "name": "@", "exchange": "mx.example.net", "preference": 0, "ttl": 600 }),
        json!({ "type": "CAA", "name": "@", "flag": 128, "tag": "issue", "value": "letsencrypt.org", "ttl": 600 }),
        json!({ "type": "SRV", "name": "@", "service": "_sip", "protocol": "_tcp", "priority": 1, "weight": 5, "port": 5060, "target": "sip.example.net", "ttl": 600 }),
        json!({ "type": "SRV", "name": "a.voice", "service": "_sip", "protocol": "_udp", "priority": 1, "weight": 5, "port": 5060, "target": "sip.example.net", "ttl": 600 }),
        json!({ "type": "HTTPS", "name": "www", "svcPriority": 1, "targetName": ".", "svcParams": "alpn=\"h2,h3\"", "ttl": 600 }),
        json!({ "type": "HTTPS", "name": "@", "port": "_8443", "scheme": "_https", "svcPriority": 0, "targetName": "cdn.example.net", "svcParams": "", "ttl": 600 }),
    ] {
        let fields = fields.as_object().unwrap().clone();
        assert_eq!(to_api(&from_api(&fields).unwrap(), "example.com").unwrap(), fields);
    }
}

#[test]
fn names_and_hosts_are_sent_the_way_the_api_takes_them() {
    let name = |name: &str| to_api(&record("A", name, "1.2.3.4", None), "example.com").unwrap()["name"].clone();
    assert_eq!([name(""), name("example.com."), name("WWW.example.com"), name("notexample.com")], ["@", "@", "www", "notexample.com"]);
    assert_eq!(to_api(&record("CNAME", "www", "app.example.net.", None), "example.com").unwrap()["cname"], "app.example.net");
}

#[test]
fn what_spaceship_would_refuse_is_an_error_here() {
    let refused = |r: DnsRecord| to_api(&r, "example.com").unwrap_err();
    assert!(refused(DnsRecord { ttl: Some(7200), ..record("A", "@", "1.2.3.4", None) }).contains("60 to 3600"));
    assert!(refused(record("SRV", "@", "5 5060 sip.example.net", None)).contains("SRV name"));
    assert!(refused(record("SRV", "_sip._tcp", "5060 sip.example.net", None)).contains("SRV value"));
    assert!(refused(record("CAA", "@", "letsencrypt.org", None)).contains("CAA value"));
    assert!(refused(record("TLSA", "@", "x", None)).contains("TLSA"));
    assert!(refused(record("A", "@", " ", None)).contains("no value"));
}

#[test]
fn a_domain_says_whether_its_records_count() {
    let status = |lifecycle: &str, provider: &str| {
        let domain: SsDomain = serde_json::from_value(json!({
            "name": "example.com", "autoRenew": true, "expirationDate": "2027-01-02T00:00:00.000Z",
            "lifecycleStatus": lifecycle, "nameservers": { "provider": provider, "hosts": [] },
        }))
        .unwrap();
        Domain::from(domain).status
    };
    assert_eq!(status("registered", "basic"), "ACTIVE");
    assert_eq!(status("registered", "custom"), "OTHER NAMESERVERS");
    assert_eq!(status("redemption", "basic"), "EXPIRED");
    assert_eq!(status("creating", "basic"), "CREATING");
}

#[tokio::test]
async fn a_list_is_read_to_its_end() {
    let (driver, _) = driver(|line| {
        let a = |address: &str| json!({ "total": 2, "items": [{ "type": "A", "name": "@", "address": address, "ttl": 600 }] });
        a(if line.contains("skip=0&") { "1.1.1.1" } else { "2.2.2.2" })
    })
    .await;
    let found: Vec<String> = driver.list_records("example.com").await.unwrap().into_iter().map(|record| record.data).collect();
    assert_eq!(found, ["1.1.1.1", "2.2.2.2"]);
}

#[tokio::test]
async fn one_record_is_changed_without_touching_the_others_of_its_name() {
    let (driver, asked) = with_zone().await;
    let old = record("A", "@", "1.1.1.1", None);
    driver.update_record("example.com", &old, record("A", "@", "3.3.3.3", None)).await.unwrap();
    driver.update_record("example.com", &old, DnsRecord { ttl: Some(60), ..old.clone() }).await.unwrap();
    driver.delete_record("example.com", &old).await.unwrap();
    let gone = json!([{ "type": "A", "name": "@", "address": "1.1.1.1" }]);
    assert_eq!(
        *asked.lock().unwrap(),
        [
            put(json!([{ "type": "A", "name": "@", "address": "3.3.3.3", "ttl": 600 }])),
            delete(gone.clone()),
            put(json!([{ "type": "A", "name": "@", "address": "1.1.1.1", "ttl": 60 }])),
            delete(gone),
        ]
    );
}

#[tokio::test]
async fn replacing_keeps_what_is_right_already() {
    let (driver, asked) = with_zone().await;
    let new = vec![record("A", "@", "2.2.2.2", None), record("A", "@", "3.3.3.3", None)];
    driver.replace_records("example.com", "A", "@", new).await.unwrap();
    driver.replace_records("example.com", "AAAA", "@", Vec::new()).await.unwrap();
    assert_eq!(
        *asked.lock().unwrap(),
        [
            put(json!([{ "type": "A", "name": "@", "address": "3.3.3.3", "ttl": 600 }])),
            delete(json!([{ "type": "A", "name": "@", "address": "1.1.1.1" }])),
        ]
    );
}

#[tokio::test]
async fn an_alias_makes_room_first_and_comes_back_when_the_new_one_is_refused() {
    let (driver, asked) = driver(|line| match line.split(' ').next() {
        Some("GET") => zone(),
        Some("PUT") => json!({ STATUS: 422, "detail": "Refused.", "data": [{ "field": "items[0].cname", "details": "not valid" }] }),
        _ => json!({}),
    })
    .await;
    let error = driver.update_record("example.com", &record("CNAME", "www", "old.example.net", None), record("CNAME", "www", "new.example.net", None)).await.unwrap_err();
    assert!(error.contains("Refused; items[0].cname: not valid") && error.contains("It was: CNAME www old.example.net"), "{error}");
    let cname = |to: &str| json!([{ "type": "CNAME", "name": "www", "cname": to, "ttl": 600 }]);
    assert_eq!(
        *asked.lock().unwrap(),
        [delete(json!([{ "type": "CNAME", "name": "www", "cname": "old.example.net" }])), put(cname("new.example.net")), put(cname("old.example.net"))]
    );
}

#[tokio::test]
async fn a_delete_without_a_good_answer_puts_the_old_record_back() {
    let (driver, asked) = driver(|line| match line.split(' ').next() {
        Some("GET") => zone(),
        Some("DELETE") => json!({ STATUS: 500, "detail": "Broken." }),
        _ => json!({}),
    })
    .await;
    let error = driver.update_record("example.com", &record("CNAME", "www", "old.example.net", None), record("CNAME", "www", "new.example.net", None)).await.unwrap_err();
    assert!(error.contains("Broken. The old record is in place"), "{error}");
    assert_eq!(asked.lock().unwrap()[1..], [put(json!([{ "type": "CNAME", "name": "www", "cname": "old.example.net", "ttl": 600 }]))]);
}

#[test]
fn a_record_written_another_way_is_not_deleted() {
    let fields = |value: Value| value.as_object().unwrap().clone();
    let aaaa = |address: &str| fields(json!({ "type": "AAAA", "name": "@", "address": address, "ttl": 600 }));
    let nothing = Swap { put: vec![], gone: vec![], gone_first: false };
    assert_eq!(swap(vec![aaaa("2001:db8::1")], vec![aaaa("2001:0DB8:0:0:0:0:0:1")]).unwrap(), nothing);
    let https = json!({ "type": "HTTPS", "name": "@", "scheme": "_https", "svcPriority": 1, "targetName": ".", "svcParams": "", "ttl": 600 });
    let shown = from_api(&fields(https.clone())).unwrap();
    assert_eq!(swap(vec![fields(https)], vec![to_api(&shown, "example.com").unwrap()]).unwrap(), nothing);
    let txt = |value: &str| fields(json!({ "type": "TXT", "name": "@", "value": value, "ttl": 600 }));
    assert_eq!(swap(vec![txt("a")], vec![txt("A")]).unwrap().gone, [txt("a")]);
}

#[tokio::test]
async fn a_changed_or_foreign_record_is_left_alone() {
    let (driver, asked) = with_zone().await;
    assert!(driver.delete_record("example.com", &record("A", "@", "9.9.9.9", None)).await.unwrap_err().contains("Reload"));
    let product = record("MX", "@", "mx.example.net", Some(5));
    assert!(driver.delete_record("example.com", &product).await.unwrap_err().contains("belongs to a product"));
    assert!(driver.update_record("example.com", &product, DnsRecord { ttl: Some(60), ..product.clone() }).await.is_err());
    assert!(driver.replace_records("example.com", "MX", "@", Vec::new()).await.is_err());
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn an_error_says_what_to_do() {
    assert!(problem(StatusCode::FORBIDDEN, r#"{"detail":"No."}"#).contains("dnsrecords:write"));
    assert!(problem(StatusCode::TOO_MANY_REQUESTS, "").contains("too many requests"));
    assert!(problem(StatusCode::BAD_GATEWAY, "<html>").contains("502"));
}

#[test]
fn a_key_that_cannot_be_sent_is_an_error() {
    for (key, secret) in [("k\ney", "secret"), ("key", "sec\nret"), ("", "secret"), ("key", "")] {
        let error = SpaceshipDriver::new(key, secret).err().unwrap();
        assert!(!error.contains("sec\n") && !error.contains("k\n"), "{error}");
    }
}
