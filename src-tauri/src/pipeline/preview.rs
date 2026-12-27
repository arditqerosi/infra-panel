//! What a version would change in the cluster's repository, compared with the one checked out.

use super::executor::Executor;
use super::versions::valid_version;
use crate::cluster::repository;
use crate::db::DbPool;
use crate::deployment::preview::{command, read, Preview};
use crate::error::CmdResult;
use crate::ssh::shell_quote;
use tauri::State;

pub(crate) async fn preview(executor: &Executor, repo: &str, version: &str) -> Result<Preview, String> {
    valid_version(version)?;
    let output = executor.run(&command(&executor.path(repo), "--tags origin", &shell_quote(version))).await?;
    if !output.ok {
        return Err(output.stderr.trim().to_string());
    }
    Ok(read(&output.stdout))
}

#[tauri::command]
pub async fn preview_version(pool: State<'_, DbPool>, cluster_id: String, version: String) -> CmdResult<Preview> {
    let cluster = repository::find(pool.inner(), &cluster_id).await?;
    let executor = Executor::for_cluster(pool.inner(), &cluster).await?;
    let repo = cluster.repo_path.as_deref().filter(|path| !path.is_empty()).ok_or("This cluster has no repository path")?;
    preview(&executor, repo, &version).await
}
