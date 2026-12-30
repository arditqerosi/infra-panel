use crate::dns::driver::{DnsDriver, DnsRecord, Domain};
use crate::dns::providers::{ANSWER_WITHIN, CONNECT_WITHIN};
use async_trait::async_trait;
use reqwest::{header, Client, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::net::Ipv6Addr;

const API_BASE: &str = "https://spaceship.dev/api/v1";
const PAGE_SIZE: usize = 100;
// Guards against an endless loop if the API ever ignores `skip`.
const MAX_PAGES: usize = 100;
const TTL: std::ops::RangeInclusive<u32> = 60..=3600;
const DEFAULT_PRIORITY: u32 = 10;

/// A record as the API has it. Every type has fields of its own.
type Fields = Map<String, Value>;

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    total: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SsDomain {
    name: String,
    auto_renew: bool,
    expiration_date: Option<String>,
    lifecycle_status: String,
    nameservers: Nameservers,
}

#[derive(Deserialize)]
struct Nameservers {
    provider: String,
}

#[derive(Deserialize)]
struct Problem {
    detail: String,
    #[serde(default)]
    data: Vec<WrongField>,
}

#[derive(Deserialize)]
struct WrongField {
    field: String,
    details: String,
}

impl From<SsDomain> for Domain {
    fn from(domain: SsDomain) -> Self {
        let status = match (domain.lifecycle_status.as_str(), domain.nameservers.provider.as_str()) {
            ("grace1" | "grace2" | "redemption", _) => "EXPIRED".to_string(),
            // Its records are at another provider, so the ones here lead nowhere.
            ("registered", "custom") => "OTHER NAMESERVERS".to_string(),
            ("registered", _) => "ACTIVE".to_string(),
            (other, _) => other.to_uppercase(),
        };
        Domain { name: domain.name, status, expires: domain.expiration_date, renew_auto: Some(domain.auto_renew) }
    }
}

fn text<'a>(fields: &'a Fields, key: &str) -> &'a str {
    fields.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(fields: &Fields, key: &str) -> u32 {
    fields.get(key).and_then(Value::as_u64).unwrap_or_default() as u32
}

/// `_sip` and `_tcp` of `voice` are `_sip._tcp.voice`, and of the domain itself `_sip._tcp`.
fn with_labels(first: &str, second: &str, name: &str) -> String {
    if name == "@" { format!("{first}.{second}") } else { format!("{first}.{second}.{name}") }
}

/// The two labels in front, and the name that they belong to.
fn split_labels(name: &str) -> Option<(&str, &str, &str)> {
    let mut parts = name.splitn(3, '.');
    Some((parts.next()?, parts.next()?, parts.next().unwrap_or("@")))
}

/// `None` for a type that the app does not show (PTR, SVCB, TLSA).
fn from_api(fields: &Fields) -> Option<DnsRecord> {
    let mut name = text(fields, "name").to_string();
    let mut priority = None;
    let record_type = text(fields, "type");
    let data = match record_type {
        "A" | "AAAA" => text(fields, "address").to_string(),
        "ALIAS" => text(fields, "aliasName").to_string(),
        "CNAME" => text(fields, "cname").to_string(),
        "NS" => text(fields, "nameserver").to_string(),
        "TXT" => text(fields, "value").to_string(),
        "MX" => {
            priority = Some(number(fields, "preference"));
            text(fields, "exchange").to_string()
        }
        "CAA" => format!("{} {} \"{}\"", number(fields, "flag"), text(fields, "tag"), text(fields, "value")),
        "SRV" => {
            name = with_labels(text(fields, "service"), text(fields, "protocol"), &name);
            priority = Some(number(fields, "priority"));
            format!("{} {} {}", number(fields, "weight"), number(fields, "port"), text(fields, "target"))
        }
        "HTTPS" => {
            if !text(fields, "port").is_empty() {
                name = with_labels(text(fields, "port"), "_https", &name);
            }
            priority = Some(number(fields, "svcPriority"));
            format!("{} {}", text(fields, "targetName"), text(fields, "svcParams")).trim_end().to_string()
        }
        _ => return None,
    };
    let ttl = fields.get("ttl").and_then(Value::as_u64).map(|ttl| ttl as u32);
    Some(DnsRecord { id: None, record_type: record_type.to_string(), name, data, ttl, priority, proxied: None })
}

/// A record that the person gave, checked before anything is written.
fn to_api(record: &DnsRecord, domain: &str) -> Result<Fields, String> {
    if let Some(ttl) = record.ttl.filter(|ttl| !TTL.contains(ttl)) {
        return Err(format!("Spaceship takes a TTL from {} to {} seconds, not {ttl}", TTL.start(), TTL.end()));
    }
    let name = record.name.trim().trim_end_matches('.').to_lowercase();
    let mut name = if name.is_empty() || name == domain { "@" } else { name.strip_suffix(&format!(".{domain}")).unwrap_or(&name) };
    let value = record.data.trim();
    if value.is_empty() {
        return Err("The record has no value".to_string());
    }
    // The API refuses a dot at the end of a host name.
    let host = |name: &str| name.trim_end_matches('.').to_string();
    let mut parts = value.split_whitespace();
    let own = match record.record_type.as_str() {
        "A" | "AAAA" => json!({ "address": value }),
        "ALIAS" => json!({ "aliasName": host(value) }),
        "CNAME" => json!({ "cname": host(value) }),
        "NS" => json!({ "nameserver": host(value) }),
        "TXT" => json!({ "value": value }),
        "MX" => json!({ "exchange": host(value), "preference": record.priority.unwrap_or(DEFAULT_PRIORITY) }),
        "CAA" => {
            let wrong = "A CAA value is: flags tag value (0 issue \"letsencrypt.org\")";
            let flag: u8 = parts.next().and_then(|part| part.parse().ok()).ok_or(wrong)?;
            let tag = parts.next().ok_or(wrong)?;
            let value = parts.collect::<Vec<_>>().join(" ");
            if value.is_empty() {
                return Err(wrong.to_string());
            }
            json!({ "flag": flag, "tag": tag, "value": value.trim_matches('"') })
        }
        "SRV" => {
            let wrong = "An SRV value is: weight port target (5 5060 sip.example.com)";
            let mut number = || parts.next().and_then(|part| part.parse::<u16>().ok()).ok_or(wrong);
            let (weight, port) = (number()?, number()?);
            let target = parts.next().ok_or(wrong)?;
            if parts.next().is_some() {
                return Err(wrong.to_string());
            }
            let (service, protocol, rest) = split_labels(name)
                .filter(|(service, protocol, _)| service.starts_with('_') && protocol.starts_with('_'))
                .ok_or("An SRV name starts with the service and the protocol (_sip._tcp)")?;
            name = rest;
            json!({
                "service": service, "protocol": protocol, "priority": record.priority.unwrap_or(DEFAULT_PRIORITY),
                "weight": weight, "port": port, "target": host(target),
            })
        }
        "HTTPS" => {
            let target = parts.next().ok_or("An HTTPS value is: target parameters (. alpn=\"h2,h3\")")?;
            let target = if target == "." { target.to_string() } else { host(target) };
            let mut own = json!({
                "svcPriority": record.priority.unwrap_or(1),
                "targetName": target,
                "svcParams": parts.collect::<Vec<_>>().join(" "),
            });
            if let Some((port, "_https", rest)) = split_labels(name) {
                own["port"] = json!(port);
                own["scheme"] = json!("_https");
                name = rest;
            }
            own
        }
        other => return Err(format!("The app cannot write {other} records at Spaceship. Add it on spaceship.com.")),
    };
    let mut fields = Fields::from_iter([("type".to_string(), json!(record.record_type)), ("name".to_string(), json!(name))]);
    if let Some(ttl) = record.ttl {
        fields.insert("ttl".to_string(), json!(ttl));
    }
    if let Value::Object(own) = own {
        fields.extend(own);
    }
    Ok(fields)
}

/// What makes it this record: Spaceship has no id, and finds a record by everything but its TTL.
fn identity(fields: &Fields) -> Fields {
    let mut fields = fields.clone();
    fields.retain(|key, value| key != "ttl" && key != "group" && !value.is_null());
    fields
}

/// As Spaceship compares them: only the value of a TXT record is case-sensitive. Two ways to write
/// one record must be equal here, or a change would add it and then delete it.
fn same(one: &Fields, other: &Fields) -> bool {
    let plain = |fields: &Fields| {
        let exact = text(fields, "type") == "TXT";
        let mut fields = identity(fields);
        if !fields.contains_key("port") {
            fields.remove("scheme");
        }
        for (key, value) in fields.iter_mut() {
            if let (Some(text), false) = (value.as_str(), exact && key == "value") {
                let address = text.parse::<Ipv6Addr>().ok().filter(|_| key == "address");
                *value = json!(address.map_or_else(|| text.to_lowercase(), |address| address.to_string()));
            }
        }
        fields
    };
    plain(one) == plain(other)
}

/// Only records that a person added can be written. The others belong to a product or service there.
fn is_locked(fields: &Fields) -> bool {
    fields.get("group").and_then(|group| group["type"].as_str()).is_some_and(|group| group != "custom")
}

/// These allow no second record of their name.
fn stands_alone(fields: &Fields) -> bool {
    matches!(text(fields, "type"), "CNAME" | "ALIAS")
}

/// What to write and what to delete, so that `new` takes the place of `old`.
#[derive(Debug, PartialEq)]
struct Swap {
    put: Vec<Fields>,
    gone: Vec<Fields>,
    /// The old ones are in the way of the new ones.
    gone_first: bool,
}

fn swap(old: Vec<Fields>, new: Vec<Fields>) -> Result<Swap, String> {
    let stays = |record: &Fields| new.iter().any(|new| same(new, record));
    let is_there = |record: &Fields| {
        old.iter().any(|old| same(old, record) && (!record.contains_key("ttl") || record.get("ttl") == old.get("ttl")))
    };
    let put: Vec<Fields> = new.iter().filter(|record| !is_there(record)).cloned().collect();
    let gone: Vec<Fields> = old.iter().filter(|record| !stays(record)).cloned().collect();
    let changes = |record: &&Fields| !stays(record) || put.iter().any(|new| same(new, record));
    if let Some(record) = old.iter().filter(changes).find(|record| is_locked(record)) {
        return Err(format!(
            "Nothing was changed: the {} record of {} belongs to a product or service at Spaceship. Change it on spaceship.com.",
            text(record, "type"),
            text(record, "name")
        ));
    }
    let in_the_way = |old: &Fields| {
        put.iter().any(|new| text(new, "name").eq_ignore_ascii_case(text(old, "name")) && (stands_alone(old) || stands_alone(new)))
    };
    let gone_first = gone.iter().any(in_the_way);
    Ok(Swap { put, gone, gone_first })
}

fn problem(status: StatusCode, body: &str) -> String {
    if status == StatusCode::TOO_MANY_REQUESTS {
        return "Spaceship error: too many requests. Wait five minutes and try again.".to_string();
    }
    let Ok(problem) = serde_json::from_str::<Problem>(body) else {
        return format!("Spaceship error: unexpected answer ({status})");
    };
    let fields: String = problem.data.iter().map(|wrong| format!("; {}: {}", wrong.field, wrong.details)).collect();
    let hint = if status == StatusCode::FORBIDDEN { ". The API key needs domains:read, dnsrecords:read and dnsrecords:write" } else { "" };
    format!("Spaceship error: {}{fields}{hint}", problem.detail.trim_end_matches('.'))
}

pub struct SpaceshipDriver {
    client: Client,
    base: String,
}

impl SpaceshipDriver {
    pub fn new(api_key: &str, api_secret: &str) -> Result<Self, String> {
        if api_key.is_empty() || api_secret.is_empty() {
            return Err("Spaceship needs the API key and the API secret".to_string());
        }
        let secret = |value: &str| {
            let mut value = header::HeaderValue::from_str(value).map_err(|_| "The API key or secret has characters that it cannot have")?;
            value.set_sensitive(true);
            Ok::<_, String>(value)
        };
        let headers = [
            (header::HeaderName::from_static("x-api-key"), secret(api_key)?),
            (header::HeaderName::from_static("x-api-secret"), secret(api_secret)?),
        ];
        let client = Client::builder()
            .default_headers(header::HeaderMap::from_iter(headers))
            .connect_timeout(CONNECT_WITHIN)
            .timeout(ANSWER_WITHIN)
            // Another host would get the key: only an `Authorization` header is dropped on the way.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client, base: API_BASE.to_string() })
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<reqwest::Response, String> {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        Err(problem(status, &response.text().await.unwrap_or_default()))
    }

    async fn all<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, String> {
        let mut found = Vec::new();
        for _ in 0..MAX_PAGES {
            let response = self.call(Method::GET, &format!("{path}?take={PAGE_SIZE}&skip={}&orderBy=name", found.len()), None).await?;
            let page: Page<T> = response.json().await.map_err(|_| "Spaceship error: unexpected answer")?;
            let empty = page.items.is_empty();
            found.extend(page.items);
            if empty || found.len() >= page.total {
                return Ok(found);
            }
        }
        Err(format!("Spaceship: the list exceeded {MAX_PAGES} pages, stopping"))
    }

    async fn records(&self, domain: &str) -> Result<Vec<Fields>, String> {
        self.all(&format!("/dns/records/{domain}")).await
    }

    /// The record that the person saw, as the API has it.
    async fn find(&self, domain: &str, original: &DnsRecord) -> Result<Fields, String> {
        let is_it = |fields: &Fields| {
            from_api(fields).is_some_and(|record| {
                record.record_type == original.record_type
                    && record.name.eq_ignore_ascii_case(&original.name)
                    && record.data == original.data
                    && record.priority == original.priority
            })
        };
        let found = self.records(domain).await?.into_iter().find(is_it);
        found.ok_or_else(|| "The record changed since you looked. Reload the list.".to_string())
    }

    /// Adds the records, or changes the TTL of those that are there. Without `force` Spaceship
    /// refuses a record that conflicts with another one.
    async fn put(&self, domain: &str, records: &[Fields]) -> Result<(), String> {
        if records.is_empty() {
            return Ok(());
        }
        self.call(Method::PUT, &format!("/dns/records/{domain}"), Some(json!({ "force": false, "items": records }))).await.map(|_| ())
    }

    async fn delete(&self, domain: &str, records: &[Fields]) -> Result<(), String> {
        if records.is_empty() {
            return Ok(());
        }
        let records: Vec<Fields> = records.iter().map(identity).collect();
        self.call(Method::DELETE, &format!("/dns/records/{domain}"), Some(json!(records))).await.map(|_| ())
    }

    async fn change(&self, domain: &str, old: Vec<Fields>, new: Vec<Fields>) -> Result<(), String> {
        let Swap { put, gone, gone_first } = swap(old, new)?;
        if !gone_first {
            // The new ones come first: when they are refused, nothing changed.
            self.put(domain, &put).await?;
            let removed = self.delete(domain, &gone).await;
            return removed.map_err(|e| if put.is_empty() { e } else { format!("The new record was added, but the old one is still there. {e}") });
        }
        let changed = match self.delete(domain, &gone).await {
            Ok(()) => self.put(domain, &put).await,
            // It can be deleted all the same, when only the answer was lost.
            refused => refused,
        };
        let Err(error) = changed else { return Ok(()) };
        let back: Vec<Fields> = gone
            .into_iter()
            .map(|mut record| {
                record.retain(|key, value| key != "group" && !value.is_null());
                record
            })
            .collect();
        match self.put(domain, &back).await {
            Ok(()) => Err(format!("{error}. The old record is in place.")),
            Err(again) => {
                let were: Vec<String> = back.iter().filter_map(from_api).map(|old| format!("{} {} {}", old.record_type, old.name, old.data)).collect();
                Err(format!("{error}. The old record could not be put back: {again}. Reload the list to see what is there now. It was: {}", were.join(", ")))
            }
        }
    }
}

#[async_trait]
impl DnsDriver for SpaceshipDriver {
    async fn list_domains(&self) -> Result<Vec<Domain>, String> {
        let domains: Vec<SsDomain> = self.all("/domains").await?;
        Ok(domains.into_iter().map(Domain::from).collect())
    }

    async fn list_records(&self, domain: &str) -> Result<Vec<DnsRecord>, String> {
        Ok(self.records(domain).await?.iter().filter_map(from_api).collect())
    }

    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String> {
        self.put(domain, &[to_api(&record, domain)?]).await
    }

    async fn update_record(&self, domain: &str, original: &DnsRecord, record: DnsRecord) -> Result<(), String> {
        let new = to_api(&record, domain)?;
        let old = self.find(domain, original).await?;
        self.change(domain, vec![old], vec![new]).await
    }

    async fn delete_record(&self, domain: &str, original: &DnsRecord) -> Result<(), String> {
        let old = self.find(domain, original).await?;
        self.change(domain, vec![old], Vec::new()).await
    }

    async fn replace_records(&self, domain: &str, record_type: &str, name: &str, records: Vec<DnsRecord>) -> Result<(), String> {
        let new = records.iter().map(|record| to_api(record, domain)).collect::<Result<Vec<_>, _>>()?;
        let mut old = self.records(domain).await?;
        old.retain(|fields| from_api(fields).is_some_and(|old| old.record_type == record_type && old.name.eq_ignore_ascii_case(name)));
        self.change(domain, old, new).await
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/dns/providers/spaceship.rs"]
mod tests;
