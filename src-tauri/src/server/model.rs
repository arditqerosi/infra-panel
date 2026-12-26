use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum AuthType {
    #[serde(rename = "key")]
    Key,
    #[serde(rename = "password")]
    Password,
}

impl Default for AuthType {
    fn default() -> Self {
        Self::Key
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: i32,
    pub username: String,
    pub auth_type: String,
    #[serde(skip_serializing)]
    pub ssh_key_encrypted: Option<Vec<u8>>,
    #[serde(skip_serializing)]
    pub password_encrypted: Option<Vec<u8>>,
    /// Looked at in the background, with a notification when something is wrong.
    pub monitored: bool,
    /// The server this one is reached through.
    #[serde(default)]
    pub jump_server_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateServer {
    pub name: String,
    pub host: String,
    pub port: Option<i32>,
    pub username: String,
    pub auth_type: AuthType,
    pub ssh_private_key: Option<String>,
    pub key_passphrase: Option<String>,
    pub password: Option<String>,
    pub jump_server_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateServer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: i32,
    pub username: String,
    pub auth_type: AuthType,
    pub ssh_private_key: Option<String>,
    pub key_passphrase: Option<String>,
    pub password: Option<String>,
    pub jump_server_id: Option<String>,
}
