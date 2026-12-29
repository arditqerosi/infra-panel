use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Domain {
    pub name: String,
    pub status: String,
    pub expires: Option<String>,
    pub renew_auto: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct DnsRecord {
    /// The provider's own id, when it has one. GoDaddy finds a record by type and name.
    #[serde(default)]
    pub id: Option<String>,
    pub record_type: String,
    pub name: String,
    pub data: String,
    pub ttl: Option<u32>,
    pub priority: Option<u32>,
    /// Cloudflare: visitors reach Cloudflare instead of the address. `None` leaves it as it is.
    #[serde(default)]
    pub proxied: Option<bool>,
}

#[async_trait]
pub trait DnsDriver: Send + Sync {
    async fn list_domains(&self) -> Result<Vec<Domain>, String>;
    async fn list_records(&self, domain: &str) -> Result<Vec<DnsRecord>, String>;
    async fn add_record(&self, domain: &str, record: DnsRecord) -> Result<(), String>;
    /// `original` is the record as it was listed.
    async fn update_record(&self, domain: &str, original: &DnsRecord, record: DnsRecord) -> Result<(), String>;
    async fn delete_record(&self, domain: &str, original: &DnsRecord) -> Result<(), String>;
    /// Makes `records` the only ones with this type and name. All of them must have both.
    async fn replace_records(&self, domain: &str, record_type: &str, name: &str, records: Vec<DnsRecord>) -> Result<(), String>;
}
