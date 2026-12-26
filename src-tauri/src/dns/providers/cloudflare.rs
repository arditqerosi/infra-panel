use crate::dns::driver::{DnsDriver, DnsRecord, Domain};
use async_trait::async_trait;
use reqwest::{header, Client, Method};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

const API_BASE: &str = "https://api.cloudflare.com/client/v4";
const ZONES_PAGE_SIZE: u32 = 50;
const RECORDS_PAGE_SIZE: u32 = 100;
// Guards against an endless loop if the API ever ignores the page.
const MAX_PAGES: u32 = 100;
/// Cloudflare's own value for "automatic".
const TTL_AUTO: u32 = 1;

#[derive(Deserialize)]
struct Answer<T> {
    success: bool,
    #[serde(default)]
    errors: Vec<ApiError>,
    result: Option<T>,
}

#[derive(Deserialize)]
struct ApiError {
    code: i64,
    message: String,
}

#[derive(Deserialize)]
struct Zone {
    id: String,
    name: String,
    status: String,
}

#[derive(Deserialize)]
struct CfRecord {
    id: String,
    #[serde(rename = "type")]
    record_type: String,
    /// The whole name (`www.example.com`).
    name: String,
    #[serde(default)]
    content: String,
    ttl: Option<u32>,
    priority: Option<u32>,
}

/// `www.example.com` in `example.com` is `www`, the domain itself is `@`.
fn short_name(name: &str, domain: &str) -> String {
    if name.eq_ignore_ascii_case(domain) {
        return "@".to_string();
    }
    name.strip_suffix(&format!(".{domain}")).unwrap_or(name).to_string()
}

fn full_name(name: &str, domain: &str) -> String {
    let name = name.trim().trim_end_matches('.');
    if name == "@" || name.is_empty() || name == domain {
        domain.to_string()
    } else if name.ends_with(&format!(".{domain}")) {
        name.to_string()
    } else {
        format!("{name}.{domain}")
    }
}

fn from_api(record: CfRecord, domain: &str) -> DnsRecord {
    let mut priority = record.priority;
    let mut data = record.content;
    // "1 . alpn=h2": the first number is the priority, which has its own field here.
    if record.record_type == "HTTPS" {
        if let Some((first, rest)) = data.split_once(' ') {
            if let Ok(number) = first.parse() {
                priority = Some(number);
                data = rest.to_string();
            }
        }
    }
    DnsRecord {
        id: Some(record.id),
        name: short_name(&record.name, domain),
        record_type: record.record_type,
        data,
        ttl: record.ttl,
        priority,
    }
}

/// What the API takes for a record. SRV, CAA and HTTPS are sent in parts, the others as text.
fn to_api(record: &DnsRecord, domain: &str) -> Result<Value, String> {
    let mut body = json!({
        "type": record.record_type,
        "name": full_name(&record.name, domain),
        "ttl": record.ttl.unwrap_or(TTL_AUTO),
    });
    let text = record.data.trim();
    let mut parts = text.split_whitespace();
    match record.record_type.as_str() {
        "SRV" => {
            let wrong = "An SRV value is: weight port target (5 5060 sip.example.com)";
            let mut number = || parts.next().and_then(|p| p.parse::<u16>().ok()).ok_or(wrong);
            let (weight, port) = (number()?, number()?);
            let target = parts.next().ok_or(wrong)?;
            if parts.next().is_some() {
                return Err(wrong.to_string());
            }
            body["data"] = json!({
                "priority": record.priority.unwrap_or(10), "weight": weight, "port": port, "target": target,
            });
        }
        "CAA" => {
            let wrong = "A CAA value is: flags tag value (0 issue \"letsencrypt.org\")";
            let flags: u8 = parts.next().and_then(|p| p.parse().ok()).ok_or(wrong)?;
            let tag = parts.next().ok_or(wrong)?;
            let value = parts.collect::<Vec<_>>().join(" ");
            if value.is_empty() {
                return Err(wrong.to_string());
            }
            body["data"] = json!({ "flags": flags, "tag": tag, "value": value.trim_matches('"') });
        }
        "HTTPS" => {
            let target = parts.next().ok_or("An HTTPS value is: target parameters (. alpn=\"h2,h3\")")?;
            body["data"] = json!({
                "priority": record.priority.unwrap_or(1),
                "target": target,
                "value": parts.collect::<Vec<_>>().join(" "),
            });
        }
        "MX" => {
            body["content"] = json!(text);
            body["priority"] = json!(record.priority.unwrap_or(10));
        }
        _ => body["content"] = json!(text),
    }
    Ok(body)
}

pub struct CloudflareDriver {
    client: Client,
}

impl CloudflareDriver {
    pub fn new(token: &str) -> Result<Self, String> {
        let mut auth = header::HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| "The API token has characters that a token cannot have")?;
        auth.set_sensitive(true);
        let client = Client::builder()
            .default_headers(header::HeaderMap::from_iter([(header::AUTHORIZATION, auth)]))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }

    async fn call<T: DeserializeOwned>(&self, method: Method, path: &str, body: Option<Value>) -> Result<T, String> {
        let mut request = self.client.request(method, format!("{API_BASE}{path}"));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        let answer: Answer<T> = response
            .json()
            .await
            .map_err(|_| format!("Cloudflare error: unexpected answer ({status})"))?;
        if !answer.success {
            let errors: Vec<String> = answer.errors.iter().map(|e| format!("{} ({})", e.message, e.code)).collect();
            return Err(format!("Cloudflare error: {}", errors.join("; ")));
        }
        answer.result.ok_or_else(|| "Cloudflare error: empty answer".to_string())
    }

    /// Every page of a list. `path` already has a query.
    async fn all<T: DeserializeOwned>(&self, path: &str, page_size: u32) -> Result<Vec<T>, String> {
        let mut found = Vec::new();
        for page in 1..=MAX_PAGES {
            let part: Vec<T> = self
                .call(Method::GET, &format!("{path}&per_page={page_size}&page={page}"), None)
                .await?;
            let last = part.len() < page_size as usize;
            found.extend(part);
            if last {
                return Ok(found);
            }
        }
        Err(format!("Cloudflare: the list exceeded {MAX_PAGES} pages, stopping"))
    }

    async fn zone(&self, domain: &str) -> Result<String, String> {
        let zones: Vec<Zone> = self.call(Method::GET, &format!("/zones?name={domain}"), None).await?;
        zones
            .into_iter()
            .next()
            .map(|zone| zone.id)
            .ok_or_else(|| format!("Cloudflare: {domain} is not in this account"))
    }

    async fn record_path(&self, domain: &str, record: &DnsRecord) -> Result<String, String> {
        let id = record.id.as_deref().filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric()));
        let id = id.ok_or("The record has no id. Reload the list.")?;
        Ok(format!("/zones/{}/dns_records/{id}", self.zone(domain).await?))
    }
}

#[async_trait]
impl DnsDriver for CloudflareDriver {
    async fn list_domains(&self) -> Result<Vec<Domain>, String> {
        let zones: Vec<Zone> = self.all("/zones?order=name", ZONES_PAGE_SIZE).await?;
        Ok(zones
            .into_iter()
            .map(|zone| Domain {
                name: zone.name,
                status: zone.status.to_uppercase(),
                // Cloudflare serves the records; when the domain ends is only known to its registrar.
                expires: None,
                renew_auto: None,
            })
            .collect())
    }

    async fn list_records(&self, domain: &str) -> Result<Vec<DnsRecord>, String> {
        let zone = self.zone(domain).await?;
        let records: Vec<CfRecord> = self
            .all(&format!("/zones/{zone}/dns_records?order=type"), RECORDS_PAGE_SIZE)
            .await?;
        Ok(records.into_iter().map(|record| from_api(record, domain)).collect())
    }

    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String> {
        let body = to_api(&record, domain)?;
        let zone = self.zone(domain).await?;
        self.call::<Value>(Method::POST, &format!("/zones/{zone}/dns_records"), Some(body))
            .await
            .map(|_| ())
    }

    async fn update_record(&self, domain: &str, original: &DnsRecord, record: DnsRecord) -> Result<(), String> {
        let body = to_api(&record, domain)?;
        let path = self.record_path(domain, original).await?;
        // PATCH: what is not named here (proxied, comment, tags) stays as it is.
        self.call::<Value>(Method::PATCH, &path, Some(body)).await.map(|_| ())
    }

    async fn delete_record(&self, domain: &str, original: &DnsRecord) -> Result<(), String> {
        let path = self.record_path(domain, original).await?;
        self.call::<Value>(Method::DELETE, &path, None).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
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
}
