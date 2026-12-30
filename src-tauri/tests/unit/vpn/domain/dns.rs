use super::*;
use crate::dns::driver::Domain;
use async_trait::async_trait;
use std::sync::Mutex;

fn record(record_type: &str, name: &str, data: &str) -> DnsRecord {
    DnsRecord { id: None, record_type: record_type.into(), name: name.into(), data: data.into(), ttl: Some(300), priority: None, proxied: None }
}

/// Keeps records in memory. Refuses to write a type in `refuses` as often as it says.
struct Fake {
    records: Mutex<Vec<DnsRecord>>,
    refuses: Mutex<(&'static str, usize)>,
}

#[async_trait]
impl DnsDriver for Fake {
    async fn list_domains(&self) -> Result<Vec<Domain>, String> {
        Ok(vec![])
    }
    async fn list_records(&self, _: &str) -> Result<Vec<DnsRecord>, String> {
        Ok(self.records.lock().unwrap().clone())
    }
    async fn add_record(&self, _: &str, _: DnsRecord) -> Result<(), String> {
        unreachable!()
    }
    async fn update_record(&self, _: &str, _: &DnsRecord, _: DnsRecord) -> Result<(), String> {
        unreachable!()
    }
    async fn delete_record(&self, _: &str, _: &DnsRecord) -> Result<(), String> {
        unreachable!()
    }
    async fn replace_records(&self, _: &str, kind: &str, name: &str, new: Vec<DnsRecord>) -> Result<(), String> {
        let mut refuses = self.refuses.lock().unwrap();
        if refuses.0 == kind && refuses.1 > 0 {
            refuses.1 -= 1;
            return Err("No.".into());
        }
        let mut records = self.records.lock().unwrap();
        records.retain(|r| !(r.record_type == kind && r.name == name));
        let cname = |r: &DnsRecord| r.name == name && r.record_type == "CNAME";
        if !new.is_empty() && (records.iter().any(cname) || kind == "CNAME" && records.iter().any(|r| r.name == name && r.record_type != "TXT")) {
            return Err("A CNAME allows nothing beside it.".into());
        }
        records.extend(new);
        Ok(())
    }
}

fn fake(records: Vec<DnsRecord>, refuses: (&'static str, usize)) -> Fake {
    Fake { records: Mutex::new(records), refuses: Mutex::new(refuses) }
}

const VPN: Ipv4Addr = Ipv4Addr::new(10, 8, 0, 1);

async fn there(fake: &Fake) -> Vec<(String, String)> {
    leading(fake.list_records("").await.unwrap(), "staging").into_iter().map(|r| (r.record_type, r.data)).collect()
}

#[tokio::test]
async fn there_and_back_for_every_kind_of_start() {
    let starts = [
        vec![record("A", "staging", "1.2.3.4"), record("A", "staging", "1.2.3.5"), record("AAAA", "staging", "2001:db8::1"), record("HTTPS", "staging", ". ipv4hint=1.2.3.4")],
        vec![record("CNAME", "staging", "app.example.net")],
        vec![record("URL", "staging", "http://www.example.com")],
        vec![],
    ];
    for old in starts {
        let others = [record("TXT", "staging", "keep"), record("A", "@", "1.2.3.4")];
        let fake = fake(old.iter().chain(&others).cloned().collect(), ("", 0));
        let now = leading(fake.list_records("").await.unwrap(), "staging");
        apply(&fake, "example.com", "staging", &now, &to_vpn(&now, "staging", VPN)).await.unwrap();
        assert_eq!(there(&fake).await, [("A".to_string(), "10.8.0.1".to_string())]);
        let seen = leading(fake.list_records("").await.unwrap(), "staging");
        assert!(leads_to(&seen, VPN));
        apply(&fake, "example.com", "staging", &seen, &now).await.unwrap();
        assert!(same(&leading(fake.list_records("").await.unwrap(), "staging"), &now));
        assert!(others.iter().all(|other| fake.records.lock().unwrap().contains(other)));
    }
}

#[tokio::test]
async fn a_failure_halfway_puts_the_old_records_back() {
    let old = vec![record("CNAME", "staging", "app.example.net")];
    let one = fake(old.clone(), ("A", 1));
    let error = apply(&one, "example.com", "staging", &old, &to_vpn(&old, "staging", VPN)).await.unwrap_err();
    assert!(error.unchanged && error.why.contains("are back") && there(&one).await == [("CNAME".to_string(), "app.example.net".to_string())]);

    let old = vec![record("A", "staging", "1.2.3.4"), record("AAAA", "staging", "2001:db8::1")];
    let both = fake(old.clone(), ("A", 9));
    let error = apply(&both, "example.com", "staging", &old, &to_vpn(&old, "staging", VPN)).await.unwrap_err();
    assert!(!error.unchanged && error.why.contains("They were: A 1.2.3.4, AAAA 2001:db8::1"), "{error:?}");
}

#[tokio::test]
async fn a_change_that_was_refused_at_once_changed_nothing() {
    let old = vec![record("A", "staging", "1.2.3.4")];
    let fake = fake(old.clone(), ("A", 9));
    let error = apply(&fake, "example.com", "staging", &old, &to_vpn(&old, "staging", VPN)).await.unwrap_err();
    assert_eq!(error, Failed { why: "No.".into(), unchanged: true });
}

#[tokio::test]
async fn records_that_changed_meanwhile_are_left_alone() {
    let fake = fake(vec![record("A", "staging", "9.9.9.9")], ("", 0));
    let seen = [record("A", "staging", "1.2.3.4")];
    assert!(apply(&fake, "example.com", "staging", &seen, &to_vpn(&seen, "staging", VPN)).await.unwrap_err().why.contains("Look again"));
    assert_eq!(there(&fake).await[0].1, "9.9.9.9");
}

#[test]
fn the_zone_of_a_domain() {
    let zones = ["example.com", "eu.example.com", "ample.com"];
    let at = |domain| place(zones.into_iter(), domain);
    assert_eq!(at("staging.eu.example.com"), Some(("eu.example.com".into(), "staging".into())));
    assert_eq!(at("a.b.example.com"), Some(("example.com".into(), "a.b".into())));
    assert_eq!(at("example.com"), Some(("example.com".into(), "@".into())));
    assert_eq!(at("notexample.com"), None);
}

#[test]
fn other_names_that_are_touched_are_named() {
    let records = [record("CNAME", "www", "example.com."), record("A", "@", "1.2.3.4"), record("CNAME", "shop", "example.net")];
    assert_eq!(also(&records, "example.com", "@", "example.com"), ["www.example.com is an alias of example.com, so it will lead to the VPN too."]);
    let wildcard = [record("A", "*", "1.2.3.4"), record("A", "own", "1.2.3.4")];
    assert_eq!(also(&wildcard, "staging.example.com", "staging", "example.com").len(), 1);
    assert!(also(&wildcard, "own.example.com", "own", "example.com").is_empty());
}

#[test]
fn an_error_ends_before_the_next_sentence() {
    assert_eq!(sentence("Cloudflare error: Refused (81057)"), "Cloudflare error: Refused (81057).");
    assert_eq!(sentence("Reload the list. "), "Reload the list.");
}
