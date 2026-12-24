use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Project {
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub repo_url: Option<String>,
    pub branch: String,
    pub deploy_path: String,
    pub compose_file: String,
    pub pre_deploy: Option<String>,
    pub post_deploy: Option<String>,
    pub auto_deploy: bool,
    pub discovered: bool,
    /// `staging`, `production` … Projects with one name are one app in several environments.
    pub environment: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProject {
    pub server_id: String,
    pub name: String,
    pub repo_url: Option<String>,
    pub branch: Option<String>,
    pub deploy_path: String,
    pub compose_file: Option<String>,
    pub pre_deploy: Option<String>,
    pub post_deploy: Option<String>,
    pub environment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateProject {
    pub id: String,
    pub name: String,
    pub repo_url: Option<String>,
    pub branch: Option<String>,
    pub deploy_path: String,
    pub compose_file: Option<String>,
    pub pre_deploy: Option<String>,
    pub post_deploy: Option<String>,
    pub environment: Option<String>,
    pub auto_deploy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredProject {
    pub name: String,
    pub deploy_path: String,
    pub compose_file: String,
    pub services: Vec<String>,
}
