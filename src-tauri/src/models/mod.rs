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
    pub password: Option<String>,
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
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Project {
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub repo_url: String,
    pub branch: String,
    pub deploy_path: String,
    pub compose_file: String,
    pub pre_deploy: Option<String>,
    pub post_deploy: Option<String>,
    pub auto_deploy: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProject {
    pub server_id: String,
    pub name: String,
    pub repo_url: String,
    pub branch: Option<String>,
    pub deploy_path: String,
    pub compose_file: Option<String>,
    pub pre_deploy: Option<String>,
    pub post_deploy: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Deployment {
    pub id: String,
    pub project_id: String,
    pub status: String, // pending, running, success, failed
    pub commit_hash: Option<String>,
    pub log: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DeploymentStatus {
    Pending,
    Running,
    Success,
    Failed,
}

impl DeploymentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Success => "success",
            Self::Failed => "failed",
        }
    }
}
