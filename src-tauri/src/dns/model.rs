use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct DnsProvider {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub api_key: String,
    pub api_secret: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDnsProvider {
    pub name: String,
    pub provider: String,
    pub api_key: String,
    pub api_secret: String,
}
