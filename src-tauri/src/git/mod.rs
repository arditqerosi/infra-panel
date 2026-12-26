//! Accounts with git hosts: to pick a repository from a list and to see a branch's latest
//! commit. Deploys do not need one, the server clones with its own key.

pub mod commands;
pub mod providers;

pub use commands::*;

use crate::db::DbPool;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct GitAccount {
    pub id: String,
    /// `github`, `gitlab` or `bitbucket`
    pub provider: String,
    /// The user name the host answered with.
    pub name: String,
    /// The e-mail address Bitbucket signs in with; empty for the others.
    pub login: String,
    /// `https://git.example.com` of a self-hosted GitLab; empty for the public hosts.
    #[serde(default)]
    pub address: String,
    pub created_at: String,
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS git_accounts (
            id TEXT PRIMARY KEY,
            provider TEXT NOT NULL,
            name TEXT NOT NULL,
            login TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;
    sqlx::query("ALTER TABLE git_accounts ADD COLUMN address TEXT NOT NULL DEFAULT ''").execute(pool).await.ok();
    Ok(())
}
