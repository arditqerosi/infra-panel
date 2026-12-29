use crate::dns::driver::{DnsDriver, DnsRecord, Domain};
use crate::dns::providers::{ANSWER_WITHIN, CONNECT_WITHIN};
use async_trait::async_trait;
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::Mutex;

const API_BASE: &str = "https://api.godaddy.com";
const DOMAINS_PAGE_SIZE: usize = 100;
const RECORDS_PAGE_SIZE: usize = 500;
// Guards against an endless loop if the API ever ignores marker/offset.
const MAX_PAGES: usize = 50;

/// A change reads the records of a name and writes them back, so two at once would undo each other.
static CHANGING: Mutex<()> = Mutex::const_new(());

#[derive(Deserialize)]
struct GdDomain {
    domain: String,
    status: String,
    expires: Option<String>,
    #[serde(rename = "renewAuto")]
    renew_auto: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone)]
struct GdRecord {
    #[serde(rename = "type")]
    record_type: String,
    name: String,
    data: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ttl: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<u32>,
    /// What the app does not show (port and weight of SRV), so that it is still there when written back.
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl From<GdDomain> for Domain {
    fn from(g: GdDomain) -> Self {
        Domain {
            name: g.domain,
            status: g.status,
            expires: g.expires,
            renew_auto: g.renew_auto,
        }
    }
}

impl From<GdRecord> for DnsRecord {
    fn from(g: GdRecord) -> Self {
        DnsRecord {
            id: None,
            record_type: g.record_type,
            name: g.name,
            data: g.data,
            ttl: g.ttl,
            priority: g.priority,
            proxied: None,
        }
    }
}

impl From<DnsRecord> for GdRecord {
    fn from(r: DnsRecord) -> Self {
        GdRecord {
            record_type: r.record_type,
            name: r.name,
            data: r.data,
            ttl: r.ttl,
            priority: r.priority,
            other: Map::new(),
        }
    }
}

pub struct GoDaddyDriver {
    client: Client,
    base: String,
}

impl GoDaddyDriver {
    pub fn new(api_key: &str, api_secret: &str) -> Result<Self, String> {
        if api_key.is_empty() || api_secret.is_empty() {
            return Err("GoDaddy needs the API key and the API secret".to_string());
        }
        let mut auth = header::HeaderValue::from_str(&format!("sso-key {api_key}:{api_secret}"))
            .map_err(|_| "The API key or secret has characters that it cannot have")?;
        auth.set_sensitive(true);
        let client = Client::builder()
            .default_headers(header::HeaderMap::from_iter([(header::AUTHORIZATION, auth)]))
            .connect_timeout(CONNECT_WITHIN)
            .timeout(ANSWER_WITHIN)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client, base: API_BASE.to_string() })
    }

    async fn check_response(&self, resp: reqwest::Response) -> Result<reqwest::Response, String> {
        if resp.status().is_success() {
            Ok(resp)
        } else {
            Err(format!(
                "GoDaddy error: {}",
                resp.text().await.unwrap_or_default()
            ))
        }
    }

    async fn all_records(&self, domain: &str) -> Result<Vec<GdRecord>, String> {
        let mut records: Vec<GdRecord> = Vec::new();

        for page_index in 0..MAX_PAGES {
            let url = format!(
                "{}/v1/domains/{}/records?offset={}&limit={}",
                self.base,
                domain,
                page_index * RECORDS_PAGE_SIZE,
                RECORDS_PAGE_SIZE
            );

            let resp = self.client.get(url).send().await.map_err(|e| e.to_string())?;
            let page = self
                .check_response(resp)
                .await?
                .json::<Vec<GdRecord>>()
                .await
                .map_err(|e| e.to_string())?;

            let page_len = page.len();
            records.extend(page);

            if page_len < RECORDS_PAGE_SIZE {
                return Ok(records);
            }
        }

        Err(format!(
            "GoDaddy: record list for {} exceeded {} pages, stopping",
            domain, MAX_PAGES
        ))
    }

    /// All records with the type and name of `original`, and which of them it is.
    async fn group_of(&self, domain: &str, original: &DnsRecord) -> Result<(Vec<GdRecord>, usize), String> {
        let mut group = self.all_records(domain).await?;
        group.retain(|record| record.record_type == original.record_type && record.name.eq_ignore_ascii_case(&original.name));
        let same = |record: &GdRecord| record.data == original.data && record.priority == original.priority;
        let at = group.iter().position(same).ok_or("The record changed since you looked. Reload the list.")?;
        // SRV records can differ only in the service or port, which the app does not show.
        if group.iter().any(|record| same(record) && record.other != group[at].other) {
            return Err("Nothing was changed: several records look the same here and differ only in their service or port. Change this one at GoDaddy.".to_string());
        }
        Ok((group, at))
    }

    /// The caller holds `CHANGING`.
    async fn add(&self, domain: &str, record: GdRecord) -> Result<(), String> {
        let request = self.client.patch(format!("{}/v1/domains/{domain}/records", self.base)).json(&[record]);
        self.check_response(request.send().await.map_err(|e| e.to_string())?).await.map(|_| ())
    }

    /// GoDaddy has no id for a record: only all records of a type and name can be written.
    async fn write_group(&self, domain: &str, record_type: &str, name: &str, records: Vec<GdRecord>) -> Result<(), String> {
        let url = format!("{}/v1/domains/{domain}/records/{record_type}/{name}", self.base);
        // An empty list is refused, so nothing is left by deleting.
        let request = if records.is_empty() { self.client.delete(url) } else { self.client.put(url).json(&records) };
        self.check_response(request.send().await.map_err(|e| e.to_string())?).await.map(|_| ())
    }
}

#[async_trait]
impl DnsDriver for GoDaddyDriver {
    async fn list_domains(&self) -> Result<Vec<Domain>, String> {
        let mut domains: Vec<Domain> = Vec::new();
        let mut marker: Option<String> = None;

        for _ in 0..MAX_PAGES {
            let mut url = format!(
                "{}/v1/domains?limit={}&statuses=ACTIVE",
                self.base, DOMAINS_PAGE_SIZE
            );
            if let Some(m) = &marker {
                url.push_str(&format!("&marker={}", m));
            }

            let resp = self.client.get(url).send().await.map_err(|e| e.to_string())?;
            let page = self
                .check_response(resp)
                .await?
                .json::<Vec<GdDomain>>()
                .await
                .map_err(|e| e.to_string())?;

            let page_len = page.len();
            marker = page.last().map(|d| d.domain.clone());
            domains.extend(page.into_iter().map(Domain::from));

            if page_len < DOMAINS_PAGE_SIZE {
                return Ok(domains);
            }
        }

        Err(format!(
            "GoDaddy: domain list exceeded {} pages, stopping",
            MAX_PAGES
        ))
    }

    async fn list_records(&self, domain: &str) -> Result<Vec<DnsRecord>, String> {
        Ok(self.all_records(domain).await?.into_iter().map(DnsRecord::from).collect())
    }

    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String> {
        let _one_at_a_time = CHANGING.lock().await;
        self.add(domain, record.into()).await
    }

    async fn update_record(
        &self,
        domain: &str,
        original: &DnsRecord,
        record: DnsRecord,
    ) -> Result<(), String> {
        let _one_at_a_time = CHANGING.lock().await;
        let (mut group, at) = self.group_of(domain, original).await?;
        if record.record_type == original.record_type && record.name.eq_ignore_ascii_case(&original.name) {
            let old = &mut group[at];
            (old.data, old.ttl, old.priority) = (record.data, record.ttl, record.priority);
            return self.write_group(domain, &original.record_type, &original.name, group).await;
        }
        // It moves to another group. The new one comes first: when it is refused, nothing changed.
        let old = group.remove(at);
        let mut new = GdRecord::from(record);
        if new.record_type == old.record_type {
            new.other = old.other;
        }
        self.add(domain, new).await?;
        let removed = self.write_group(domain, &original.record_type, &original.name, group).await;
        removed.map_err(|e| format!("The new record was added, but the old one is still there. {e}"))
    }

    async fn delete_record(
        &self,
        domain: &str,
        original: &DnsRecord,
    ) -> Result<(), String> {
        let _one_at_a_time = CHANGING.lock().await;
        let (mut group, at) = self.group_of(domain, original).await?;
        group.remove(at);
        self.write_group(domain, &original.record_type, &original.name, group).await
    }

    async fn replace_records(&self, domain: &str, record_type: &str, name: &str, records: Vec<DnsRecord>) -> Result<(), String> {
        let _one_at_a_time = CHANGING.lock().await;
        self.write_group(domain, record_type, name, records.into_iter().map(GdRecord::from).collect()).await
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/dns/providers/godaddy.rs"]
mod tests;
