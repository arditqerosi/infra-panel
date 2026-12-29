use crate::dns::driver::{DnsDriver, DnsRecord, Domain};
use crate::dns::providers::{ANSWER_WITHIN, CONNECT_WITHIN};
use async_trait::async_trait;
use chrono::NaiveDate;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use tokio::sync::Mutex;

const API_BASE: &str = "https://api.namecheap.com/xml.response";
/// Namecheap's test site, with accounts and domains of its own.
const SANDBOX_BASE: &str = "https://api.sandbox.namecheap.com/xml.response";
/// The parameter is required, but Namecheap checks the address that the request comes from.
const CLIENT_IP: &str = "127.0.0.1";
const DOMAINS_PAGE_SIZE: usize = 100;
// Guards against an endless loop if the API ever ignores the page.
const MAX_PAGES: usize = 50;
/// What `setHosts` takes. HTTPS does not exist here. SRV has a call of its own: those records are
/// not listed, and stay as they are when the others are written (tried in the sandbox).
const TYPES: [&str; 12] = ["A", "AAAA", "ALIAS", "CAA", "CNAME", "MX", "MXE", "NS", "TXT", "URL", "URL301", "FRAME"];
const TTL: std::ops::RangeInclusive<u32> = 60..=60000;
const DEFAULT_PRIORITY: u32 = 10;

/// A change reads all records and writes all of them back, so two at once would undo each other.
static CHANGING: Mutex<()> = Mutex::const_new(());

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "@Status")]
    status: String,
    #[serde(rename = "Errors", default)]
    errors: ApiErrors,
    #[serde(rename = "CommandResponse")]
    response: Option<Response>,
}

#[derive(Default, Deserialize)]
struct ApiErrors {
    #[serde(rename = "Error", default)]
    all: Vec<ApiError>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(rename = "@Number", default)]
    number: String,
    #[serde(rename = "$text", default)]
    message: String,
}

#[derive(Default, Deserialize)]
struct Response {
    #[serde(rename = "DomainGetListResult")]
    domains: Option<DomainList>,
    #[serde(rename = "Paging")]
    paging: Option<Paging>,
    #[serde(rename = "DomainDNSGetHostsResult")]
    zone: Option<Zone>,
    #[serde(rename = "DomainDNSSetHostsResult")]
    written: Option<Written>,
}

#[derive(Deserialize)]
struct DomainList {
    #[serde(rename = "Domain", default)]
    all: Vec<NcDomain>,
}

#[derive(Deserialize)]
struct NcDomain {
    #[serde(rename = "@Name")]
    name: String,
    /// `11/19/2026`: month, day, year.
    #[serde(rename = "@Expires", default)]
    expires: String,
    #[serde(rename = "@IsExpired")]
    is_expired: bool,
    #[serde(rename = "@AutoRenew")]
    auto_renew: bool,
    #[serde(rename = "@IsOurDNS")]
    is_our_dns: bool,
}

#[derive(Deserialize)]
struct Paging {
    #[serde(rename = "TotalItems")]
    total: usize,
}

#[derive(Deserialize)]
struct Zone {
    #[serde(rename = "@EmailType", default)]
    email_type: String,
    #[serde(rename = "@IsUsingOurDNS")]
    is_using_our_dns: bool,
    // The documentation writes `Host`, the API answers `host`.
    #[serde(rename = "host", alias = "Host", default)]
    hosts: Vec<Host>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Host {
    /// A changed record gets a new one, so a record is found by what is in it.
    #[serde(rename = "@HostId", alias = "@HostID", default)]
    id: String,
    #[serde(rename = "@Name")]
    name: String,
    #[serde(rename = "@Type")]
    record_type: String,
    #[serde(rename = "@Address")]
    address: String,
    /// Namecheap answers 10 for every record. It only means something for MX.
    #[serde(rename = "@MXPref")]
    priority: Option<u32>,
    #[serde(rename = "@TTL")]
    ttl: Option<u32>,
}

#[derive(Deserialize)]
struct Written {
    #[serde(rename = "@IsSuccess")]
    is_success: bool,
}

impl From<NcDomain> for Domain {
    fn from(domain: NcDomain) -> Self {
        let status = match (domain.is_expired, domain.is_our_dns) {
            (true, _) => "EXPIRED",
            // Its records are at another provider, so the ones here lead nowhere.
            (false, false) => "OTHER NAMESERVERS",
            (false, true) => "ACTIVE",
        };
        let expires = NaiveDate::parse_from_str(&domain.expires, "%m/%d/%Y").ok();
        Domain {
            name: domain.name,
            status: status.to_string(),
            expires: expires.map(|day| format!("{day}T00:00:00Z")),
            renew_auto: Some(domain.auto_renew),
        }
    }
}

impl From<Host> for DnsRecord {
    fn from(host: Host) -> Self {
        DnsRecord {
            id: Some(host.id).filter(|id| !id.is_empty()),
            priority: host.priority.filter(|_| host.record_type == "MX"),
            record_type: host.record_type,
            name: host.name,
            data: host.address,
            ttl: host.ttl,
            proxied: None,
        }
    }
}

/// A record that the person gave, checked before anything is written.
fn to_host(record: DnsRecord, domain: &str) -> Result<Host, String> {
    if !TYPES.contains(&record.record_type.as_str()) {
        return Err(format!("Namecheap's API takes no {} records. Add it on namecheap.com.", record.record_type));
    }
    if let Some(ttl) = record.ttl.filter(|ttl| !TTL.contains(ttl)) {
        return Err(format!("Namecheap takes a TTL from {} to {} seconds, not {ttl}", TTL.start(), TTL.end()));
    }
    // Namecheap refused a name with a capital letter. DNS makes no difference between them.
    let name = record.name.trim().trim_end_matches('.').to_lowercase();
    let name = if name.is_empty() || name == domain { "@" } else { name.strip_suffix(&format!(".{domain}")).unwrap_or(&name) };
    let address = record.data.trim();
    if address.is_empty() {
        return Err("The record has no value".to_string());
    }
    Ok(Host {
        id: String::new(),
        name: name.to_string(),
        address: address.to_string(),
        priority: (record.record_type == "MX").then(|| record.priority.unwrap_or(DEFAULT_PRIORITY)),
        record_type: record.record_type,
        ttl: record.ttl,
    })
}

enum Change<'a> {
    Add(DnsRecord),
    Update(&'a DnsRecord, DnsRecord),
    Delete(&'a DnsRecord),
    Replace { record_type: &'a str, name: &'a str, records: Vec<DnsRecord> },
}

fn position(hosts: &[Host], original: &DnsRecord) -> Result<usize, String> {
    let same = |host: &Host| {
        host.record_type == original.record_type
            && host.name.eq_ignore_ascii_case(&original.name)
            && host.address == original.data
            && (host.record_type != "MX" || host.priority == original.priority)
    };
    hosts.iter().position(same).ok_or_else(|| "The record changed since you looked. Reload the list.".to_string())
}

/// All records of the domain after the change.
fn changed(mut hosts: Vec<Host>, change: Change, domain: &str) -> Result<Vec<Host>, String> {
    match change {
        Change::Add(record) => hosts.push(to_host(record, domain)?),
        Change::Update(original, record) => {
            let at = position(&hosts, original)?;
            hosts[at] = to_host(record, domain)?;
        }
        Change::Delete(original) => {
            hosts.remove(position(&hosts, original)?);
        }
        Change::Replace { record_type, name, records } => {
            let new = records.into_iter().map(|record| to_host(record, domain)).collect::<Result<Vec<_>, _>>()?;
            hosts.retain(|host| host.record_type != record_type || !host.name.eq_ignore_ascii_case(name));
            hosts.extend(new);
        }
    }
    if hosts.is_empty() {
        return Err("This would leave the domain without any record. Add another record first.".to_string());
    }
    Ok(hosts)
}

/// The mail setting to send with the records. Under a wrong one Namecheap drops MX records without
/// an error. `None` leaves the setting as it is.
fn email_type(now: &str, before: &[Host], after: &[Host]) -> Result<Option<String>, String> {
    let has = |hosts: &[Host], kind: &str| hosts.iter().any(|host| host.record_type == kind);
    let (mx, mxe) = (has(after, "MX"), has(after, "MXE"));
    let none = now.is_empty() || now == "NONE";
    match now {
        _ if !mx && !mxe => Ok(None),
        // It is kept under this setting, but mail no longer arrives.
        _ if mx && mxe && !(has(before, "MX") && has(before, "MXE")) => {
            Err("Namecheap does not use an MXE record beside MX records. Remove the one kind first.".to_string())
        }
        "MX" if !mx && !has(before, "MXE") => Ok(Some("MXE".to_string())),
        "MX" => Ok(Some("MX".to_string())),
        "MXE" if !mx => Ok(Some("MXE".to_string())),
        // The first mail record of a domain that had no mail.
        _ if none && !has(before, "MX") && !has(before, "MXE") => Ok(Some(if mx { "MX" } else { "MXE" }.to_string())),
        _ => Err(format!(
            "The mail setting of this domain at Namecheap is {}, which does not keep these MX records. Choose \"Custom MX\" under Mail Settings on namecheap.com first.",
            if now.is_empty() { "NONE" } else { now }
        )),
    }
}

fn host_params(hosts: &[Host]) -> Vec<(String, String)> {
    let mut params = Vec::new();
    for (index, host) in hosts.iter().enumerate() {
        let number = index + 1;
        params.push((format!("HostName{number}"), host.name.clone()));
        params.push((format!("RecordType{number}"), host.record_type.clone()));
        params.push((format!("Address{number}"), host.address.clone()));
        if let Some(priority) = host.priority.filter(|_| host.record_type == "MX") {
            params.push((format!("MXPref{number}"), priority.to_string()));
        }
        if let Some(ttl) = host.ttl {
            params.push((format!("TTL{number}"), ttl.to_string()));
        }
    }
    params
}

/// `example.co.uk` is `example` and `co.uk`. Only registered domains come here, never a subdomain.
fn domain_params(domain: &str) -> Result<Vec<(String, String)>, String> {
    let (name, ending) = domain.split_once('.').ok_or("This is not a whole domain name")?;
    Ok(vec![("SLD".to_string(), name.to_string()), ("TLD".to_string(), ending.to_string())])
}

fn read(text: &str) -> Result<Response, String> {
    let answer: Answer = quick_xml::de::from_str(text).map_err(|_| "Namecheap error: unexpected answer")?;
    if answer.status == "OK" {
        return answer.response.ok_or_else(|| "Namecheap error: empty answer".to_string());
    }
    let errors: Vec<String> = answer.errors.all.iter().map(|error| format!("{} ({})", error.message.trim(), error.number)).collect();
    let errors = errors.join("; ");
    let hint = if errors.to_lowercase().contains("request ip") {
        ". Add this address on namecheap.com under Profile, Tools, API Access, Whitelisted IPs"
    } else {
        ""
    };
    Err(format!("Namecheap error: {errors}{hint}"))
}

/// `NAMECHEAP_SANDBOX=1` only counts in a development build.
fn api_base(development: bool, sandbox: Option<&str>) -> &'static str {
    if development && sandbox == Some("1") { SANDBOX_BASE } else { API_BASE }
}

pub struct NamecheapDriver {
    client: Client,
    base: String,
    user: String,
    key: String,
}

impl NamecheapDriver {
    pub fn new(user: &str, key: &str) -> Result<Self, String> {
        if user.is_empty() || key.is_empty() {
            return Err("Namecheap needs the username and the API key".to_string());
        }
        let client = Client::builder()
            .connect_timeout(CONNECT_WITHIN)
            .timeout(ANSWER_WITHIN)
            .build()
            .map_err(|e| e.to_string())?;
        let base = api_base(cfg!(debug_assertions), std::env::var("NAMECHEAP_SANDBOX").ok().as_deref());
        Ok(Self { client, base: base.to_string(), user: user.to_string(), key: key.to_string() })
    }

    /// The key goes in the body: an address ends up in error texts.
    async fn call(&self, command: &str, params: Vec<(String, String)>) -> Result<Response, String> {
        let who = [("ApiUser", self.user.as_str()), ("ApiKey", &self.key), ("UserName", &self.user), ("ClientIp", CLIENT_IP), ("Command", command)];
        let form: Vec<(&str, &str)> = who.into_iter().chain(params.iter().map(|(name, value)| (name.as_str(), value.as_str()))).collect();
        let response = self.client.post(&self.base).form(&form).send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        if status == StatusCode::METHOD_NOT_ALLOWED {
            return Err("Namecheap error: too many requests. Wait a minute and try again.".to_string());
        }
        if !status.is_success() {
            return Err(format!("Namecheap error: unexpected answer ({status})"));
        }
        read(&response.text().await.map_err(|e| e.to_string())?)
    }

    async fn zone(&self, domain: &str) -> Result<Zone, String> {
        let zone = self.call("namecheap.domains.dns.getHosts", domain_params(domain)?).await?.zone;
        let zone = zone.ok_or("Namecheap error: the answer has no records")?;
        if !zone.is_using_our_dns {
            return Err(format!("{domain} uses the nameservers of another provider. Change its records there."));
        }
        Ok(zone)
    }

    async fn change(&self, domain: &str, change: Change<'_>) -> Result<(), String> {
        let _one_at_a_time = CHANGING.lock().await;
        let zone = self.zone(domain).await?;
        let hosts = changed(zone.hosts.clone(), change, domain)?;
        if hosts == zone.hosts {
            return Ok(());
        }
        let email_type = email_type(&zone.email_type, &zone.hosts, &hosts)?;
        let mut params = domain_params(domain)?;
        params.extend(email_type.map(|kind| ("EmailType".to_string(), kind)));
        params.extend(host_params(&hosts));
        let written = self.call("namecheap.domains.dns.setHosts", params).await?.written;
        // A refused write also answers "OK".
        if !written.is_some_and(|written| written.is_success) {
            return Err("Namecheap refused the records without a reason. Nothing was changed.".to_string());
        }
        Ok(())
    }
}

#[async_trait]
impl DnsDriver for NamecheapDriver {
    async fn list_domains(&self) -> Result<Vec<Domain>, String> {
        let mut domains: Vec<Domain> = Vec::new();
        for page in 1..=MAX_PAGES {
            let params = vec![("Page".to_string(), page.to_string()), ("PageSize".to_string(), DOMAINS_PAGE_SIZE.to_string())];
            let answer = self.call("namecheap.domains.getList", params).await?;
            let found = answer.domains.ok_or("Namecheap error: the answer has no domains")?.all;
            let last = found.len() < DOMAINS_PAGE_SIZE;
            domains.extend(found.into_iter().map(Domain::from));
            if last || answer.paging.is_some_and(|paging| domains.len() >= paging.total) {
                return Ok(domains);
            }
        }
        Err(format!("Namecheap: the list exceeded {MAX_PAGES} pages, stopping"))
    }

    async fn list_records(&self, domain: &str) -> Result<Vec<DnsRecord>, String> {
        Ok(self.zone(domain).await?.hosts.into_iter().map(DnsRecord::from).collect())
    }

    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String> {
        self.change(domain, Change::Add(record)).await
    }

    async fn update_record(&self, domain: &str, original: &DnsRecord, record: DnsRecord) -> Result<(), String> {
        self.change(domain, Change::Update(original, record)).await
    }

    async fn delete_record(&self, domain: &str, original: &DnsRecord) -> Result<(), String> {
        self.change(domain, Change::Delete(original)).await
    }

    async fn replace_records(&self, domain: &str, record_type: &str, name: &str, records: Vec<DnsRecord>) -> Result<(), String> {
        self.change(domain, Change::Replace { record_type, name, records }).await
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/dns/providers/namecheap.rs"]
mod tests;
