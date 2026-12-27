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
    /// Back up the databases before each deploy; a failed backup stops the deploy.
    pub backup_before_deploy: bool,
    /// `daily` or `weekly` (on Mondays), at `backup_hour` of this computer's clock.
    #[serde(default)]
    pub backup_schedule: Option<String>,
    #[serde(default)]
    pub backup_hour: i64,
    /// Where backups are copied to: `local` (this computer) or a server's id.
    #[serde(default)]
    pub backup_copy_to: Option<String>,
    /// `app`, or `ci`: then this app only starts and shows the CI.
    #[serde(default = "by_app")]
    pub deployed_by: String,
    /// Only a commit whose CI passed is deployed.
    #[serde(default)]
    pub only_when_ci_passed: bool,
    pub created_at: String,
}

pub const BY_APP: &str = "app";
pub const BY_CI: &str = "ci";

/// For a file of an older app, which had no such choice.
fn by_app() -> String {
    BY_APP.to_string()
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
    pub backup_before_deploy: bool,
    pub backup_schedule: Option<String>,
    pub backup_hour: i64,
    pub backup_copy_to: Option<String>,
    pub deployed_by: String,
    pub only_when_ci_passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredProject {
    pub name: String,
    pub deploy_path: String,
    pub compose_file: String,
    pub services: Vec<String>,
}
