use crate::dns::driver::{DnsDriver, DnsRecord, Domain};
use crate::dns::providers::{ANSWER_WITHIN, CONNECT_WITHIN};
use async_trait::async_trait;
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};

const API_BASE: &str = "https://api.godaddy.com";
const DOMAINS_PAGE_SIZE: usize = 100;
const RECORDS_PAGE_SIZE: usize = 500;
// Guards against an endless loop if the API ever ignores marker/offset.
const MAX_PAGES: usize = 50;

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
        }
    }
}

pub struct GoDaddyDriver {
    client: Client,
    base: String,
}

impl GoDaddyDriver {
    pub fn new(api_key: &str, api_secret: &str) -> Self {
        let mut headers = header::HeaderMap::new();
        let auth = format!("sso-key {}:{}", api_key, api_secret);
        headers.insert(
            header::AUTHORIZATION,
            auth.parse().expect("invalid auth header"),
        );
        let client = Client::builder()
            .default_headers(headers)
            .connect_timeout(CONNECT_WITHIN)
            .timeout(ANSWER_WITHIN)
            .build()
            .expect("failed to build HTTP client");
        Self { client, base: API_BASE.to_string() }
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
        let mut records: Vec<DnsRecord> = Vec::new();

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
            records.extend(page.into_iter().map(DnsRecord::from));

            if page_len < RECORDS_PAGE_SIZE {
                return Ok(records);
            }
        }

        Err(format!(
            "GoDaddy: record list for {} exceeded {} pages, stopping",
            domain, MAX_PAGES
        ))
    }

    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String> {
        let resp = self
            .client
            .patch(format!("{}/v1/domains/{}/records", self.base, domain))
            .json(&vec![GdRecord::from(record)])
            .send()
            .await
            .map_err(|e| e.to_string())?;

        self.check_response(resp).await?;
        Ok(())
    }

    async fn update_record(
        &self,
        domain: &str,
        original: &DnsRecord,
        record: DnsRecord,
    ) -> Result<(), String> {
        let resp = self
            .client
            .put(format!(
                "{}/v1/domains/{}/records/{}/{}",
                self.base, domain, original.record_type, original.name
            ))
            .json(&vec![GdRecord::from(record)])
            .send()
            .await
            .map_err(|e| e.to_string())?;

        self.check_response(resp).await?;
        Ok(())
    }

    async fn delete_record(
        &self,
        domain: &str,
        original: &DnsRecord,
    ) -> Result<(), String> {
        let resp = self
            .client
            .delete(format!(
                "{}/v1/domains/{}/records/{}/{}",
                self.base, domain, original.record_type, original.name
            ))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        self.check_response(resp).await?;
        Ok(())
    }

    async fn replace_records(&self, domain: &str, record_type: &str, name: &str, records: Vec<DnsRecord>) -> Result<(), String> {
        let url = format!("{}/v1/domains/{domain}/records/{record_type}/{name}", self.base);
        // An empty list is refused, so nothing is left by deleting.
        let request = if records.is_empty() {
            self.client.delete(url)
        } else {
            self.client.put(url).json(&records.into_iter().map(GdRecord::from).collect::<Vec<_>>())
        };
        self.check_response(request.send().await.map_err(|e| e.to_string())?).await.map(|_| ())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/dns/providers/godaddy.rs"]
mod tests;
