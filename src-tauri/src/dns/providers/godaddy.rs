use crate::dns::driver::{DnsDriver, DnsRecord, Domain};
use async_trait::async_trait;
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};

const API_BASE: &str = "https://api.godaddy.com";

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
            record_type: g.record_type,
            name: g.name,
            data: g.data,
            ttl: g.ttl,
            priority: g.priority,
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
            .build()
            .expect("failed to build HTTP client");
        Self { client }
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
        let resp = self
            .client
            .get(format!("{}/v1/domains?limit=100&statuses=ACTIVE", API_BASE))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        self.check_response(resp)
            .await?
            .json::<Vec<GdDomain>>()
            .await
            .map_err(|e| e.to_string())
            .map(|v| v.into_iter().map(Into::into).collect())
    }

    async fn list_records(&self, domain: &str) -> Result<Vec<DnsRecord>, String> {
        let resp = self
            .client
            .get(format!("{}/v1/domains/{}/records", API_BASE, domain))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        self.check_response(resp)
            .await?
            .json::<Vec<GdRecord>>()
            .await
            .map_err(|e| e.to_string())
            .map(|v| v.into_iter().map(Into::into).collect())
    }

    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String> {
        let resp = self
            .client
            .patch(format!("{}/v1/domains/{}/records", API_BASE, domain))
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
        record_type: &str,
        name: &str,
        record: DnsRecord,
    ) -> Result<(), String> {
        let resp = self
            .client
            .put(format!(
                "{}/v1/domains/{}/records/{}/{}",
                API_BASE, domain, record_type, name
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
        record_type: &str,
        name: &str,
    ) -> Result<(), String> {
        let resp = self
            .client
            .delete(format!(
                "{}/v1/domains/{}/records/{}/{}",
                API_BASE, domain, record_type, name
            ))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        self.check_response(resp).await?;
        Ok(())
    }
}
