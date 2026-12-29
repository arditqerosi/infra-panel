use super::*;
use serde_json::{json, Value};

const HOSTS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ApiResponse Status="OK" xmlns="http://api.namecheap.com/xml.response">
  <Errors /><Warnings />
  <RequestedCommand>namecheap.domains.dns.gethosts</RequestedCommand>
  <CommandResponse Type="namecheap.domains.dns.getHosts">
    <DomainDNSGetHostsResult Domain="example.com" EmailType="MX" IsUsingOurDNS="true">
      <host HostId="1" Name="@" Type="MX" Address="mail.example.com." MXPref="5" TTL="1800" AssociatedAppTitle="" FriendlyName="" IsActive="true" IsDDNSEnabled="false" />
      <host HostId="2" Name="www" Type="A" Address="1.2.3.4" MXPref="10" TTL="1799" IsActive="true" />
      <host HostId="3" Name="@" Type="TXT" Address="v=spf1 a &amp; b" MXPref="10" TTL="1799" IsActive="true" />
    </DomainDNSGetHostsResult>
  </CommandResponse>
  <ExecutionTime>0.4</ExecutionTime>
</ApiResponse>"#;
const WRITTEN: &str = r#"<ApiResponse Status="OK"><Errors /><CommandResponse><DomainDNSSetHostsResult Domain="example.com" IsSuccess="true"><Warnings /></DomainDNSSetHostsResult></CommandResponse></ApiResponse>"#;
const REFUSED: &str = r#"<ApiResponse Status="OK"><Errors /><CommandResponse><DomainDNSSetHostsResult Domain="example.com" IsSuccess="false"><Warnings /></DomainDNSSetHostsResult></CommandResponse></ApiResponse>"#;

fn record(record_type: &str, name: &str, data: &str) -> DnsRecord {
    DnsRecord { id: None, record_type: record_type.into(), name: name.into(), data: data.into(), ttl: Some(600), priority: None, proxied: None }
}

fn hosts() -> Vec<Host> {
    read(HOSTS).unwrap().zone.unwrap().hosts
}

fn driver(base: String) -> NamecheapDriver {
    NamecheapDriver { base, ..NamecheapDriver::new("me", "key").unwrap() }
}

fn answer(line: &str, set: &str) -> Value {
    json!(if line.contains("getHosts") { HOSTS } else { set })
}

fn writes(asked: &crate::dns::providers::fake_api::Asked) -> Vec<String> {
    asked.lock().unwrap().iter().map(|(line, _)| line.clone()).filter(|line| line.contains("setHosts")).collect()
}

#[test]
fn only_mx_records_show_a_priority() {
    let records: Vec<DnsRecord> = hosts().into_iter().map(DnsRecord::from).collect();
    assert_eq!(records.iter().map(|r| r.priority).collect::<Vec<_>>(), [Some(5), None, None]);
    assert_eq!(records[2].data, "v=spf1 a & b");
}

#[test]
fn domains_say_when_they_end_and_whether_namecheap_serves_them() {
    let list = r#"<ApiResponse Status="OK"><Errors /><CommandResponse><DomainGetListResult>
        <Domain ID="1" Name="example.com" Expires="06/02/2027" IsExpired="false" AutoRenew="true" IsOurDNS="true" />
        <Domain ID="2" Name="example.net" Expires="06/02/2027" IsExpired="false" AutoRenew="false" IsOurDNS="false" />
        <Domain ID="3" Name="example.org" Expires="06/02/2020" IsExpired="true" AutoRenew="false" IsOurDNS="true" />
        </DomainGetListResult><Paging><TotalItems>3</TotalItems><CurrentPage>1</CurrentPage><PageSize>100</PageSize></Paging></CommandResponse></ApiResponse>"#;
    let answer = read(list).unwrap();
    assert_eq!(answer.paging.unwrap().total, 3);
    let domains: Vec<Domain> = answer.domains.unwrap().all.into_iter().map(Domain::from).collect();
    assert_eq!(domains.iter().map(|d| d.status.as_str()).collect::<Vec<_>>(), ["ACTIVE", "OTHER NAMESERVERS", "EXPIRED"]);
    assert_eq!((domains[0].expires.as_deref(), domains[0].renew_auto), (Some("2027-06-02T00:00:00Z"), Some(true)));
    assert!(chrono::DateTime::parse_from_rfc3339(domains[0].expires.as_deref().unwrap()).is_ok());
}

#[test]
fn an_error_is_told_and_a_refused_address_says_what_to_do() {
    let error = |text: &str| read(&format!(r#"<ApiResponse Status="ERROR"><Errors><Error Number="1011150">{text}</Error></Errors></ApiResponse>"#)).err().unwrap();
    assert_eq!(error("Something"), "Namecheap error: Something (1011150)");
    assert!(error("Invalid request IP: 1.2.3.4").contains("1.2.3.4 (1011150). Add this address"));
    assert!(read("<html>no</html>").is_err());
}

#[test]
fn a_change_keeps_every_other_record() {
    let (all, spf) = (hosts(), DnsRecord::from(hosts().remove(2)));
    let names = |hosts: Vec<Host>| hosts.into_iter().map(|h| format!("{} {} {}", h.record_type, h.name, h.address)).collect::<Vec<_>>();
    let after = |change| changed(all.clone(), change, "example.com");
    let (mx, www, txt) = ("MX @ mail.example.com.", "A www 1.2.3.4", "TXT @ v=spf1 a & b");
    assert_eq!(names(after(Change::Add(record("A", "Api.example.com", "1.2.3.5"))).unwrap()), [mx, www, txt, "A api 1.2.3.5"]);
    assert_eq!(names(after(Change::Update(&spf, record("TXT", "@", "new"))).unwrap()), [mx, www, "TXT @ new"]);
    assert_eq!(names(after(Change::Delete(&spf)).unwrap()), [mx, www]);
    let replace = |records| Change::Replace { record_type: "A", name: "WWW", records };
    assert_eq!(names(after(replace(vec![record("A", "www", "9.9.9.9")])).unwrap()), [mx, txt, "A www 9.9.9.9"]);
    assert_eq!(names(after(replace(vec![])).unwrap()), [mx, txt]);
}

#[test]
fn what_cannot_be_written_safely_is_refused() {
    let refused = |change: Change| changed(hosts(), change, "example.com").is_err();
    let stale = record("A", "www", "8.8.8.8");
    assert!(refused(Change::Delete(&stale)), "it changed since the person looked");
    assert!(refused(Change::Add(record("SRV", "_sip._tcp", "5 5060 sip.example.com"))));
    assert!(refused(Change::Add(DnsRecord { ttl: Some(1), ..record("A", "www", "1.2.3.4") })));
    let only = vec![hosts().remove(1)];
    assert!(changed(only, Change::Delete(&record("A", "www", "1.2.3.4")), "example.com").is_err(), "the last record");
}

#[test]
fn mx_records_are_never_sent_under_a_setting_that_drops_them() {
    let (mx, other) = (vec![hosts().remove(0)], vec![hosts().remove(1)]);
    assert_eq!(email_type("MX", &mx, &mx), Ok(Some("MX".into())));
    assert_eq!(email_type("NONE", &other, &mx), Ok(Some("MX".into())));
    assert_eq!(email_type("FWD", &other, &other), Ok(None));
    assert!(email_type("FWD", &other, &mx).is_err());
    assert!(email_type("GMAIL", &mx, &mx).is_err());
    let mxe = vec![Host { record_type: "MXE".into(), address: "1.2.3.4".into(), ..mx[0].clone() }];
    assert_eq!(email_type("MX", &mx, &mxe), Ok(Some("MXE".into())), "under MX it would not be served");
    assert_eq!(email_type("MX", &other, &mxe), Ok(Some("MXE".into())));
    assert_eq!(email_type("MXE", &mxe, &mxe), Ok(Some("MXE".into())));
    assert!(email_type("MX", &mx, &[mx.clone(), mxe].concat()).is_err());
}

#[test]
fn a_domain_is_split_at_its_first_dot() {
    let parts = domain_params("example.co.uk").unwrap();
    assert_eq!((parts[0].1.as_str(), parts[1].1.as_str()), ("example", "co.uk"));
}

#[tokio::test]
async fn adding_sends_the_old_records_too() {
    let (base, asked) = crate::dns::providers::fake_api::serve(|line| answer(line, WRITTEN)).await;
    driver(base).add_record("example.com", record("A", "api", "1.2.3.5")).await.unwrap();
    let writes = writes(&asked);
    assert_eq!(writes.len(), 1);
    for part in [
        "SLD=example&TLD=com&EmailType=MX",
        "HostName1=%40&RecordType1=MX&Address1=mail.example.com.&MXPref1=5&TTL1=1800",
        "HostName2=www&RecordType2=A&Address2=1.2.3.4&TTL2=1799",
        "Address3=v%3Dspf1+a+%26+b",
        "HostName4=api&RecordType4=A&Address4=1.2.3.5&TTL4=600",
    ] {
        assert!(writes[0].contains(part), "{part} is not in {}", writes[0]);
    }
}

#[tokio::test]
async fn a_refused_write_is_an_error() {
    let (base, _) = crate::dns::providers::fake_api::serve(|line| answer(line, REFUSED)).await;
    assert!(driver(base).add_record("example.com", record("A", "api", "1.2.3.5")).await.is_err());
}

#[test]
fn only_a_development_build_can_use_the_sandbox() {
    assert_eq!(api_base(true, Some("1")), SANDBOX_BASE);
    for (development, sandbox) in [(true, None), (true, Some("0")), (false, Some("1"))] {
        assert_eq!(api_base(development, sandbox), API_BASE);
    }
}
