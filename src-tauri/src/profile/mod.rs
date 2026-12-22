pub mod model;

use crate::cluster::model::Cluster;
use crate::cluster::service::expand_home;
use crate::cluster::repository;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::pipeline::executor::Executor;
use crate::pipeline::versions::valid_version;
use crate::ssh::shell_quote;
use model::Profile;
use serde::Serialize;
use tauri::State;

#[derive(Debug, Serialize)]
pub struct LoadedProfile {
    pub profile: Profile,
    /// Where it was read from, for the screen.
    pub source: String,
}

/// Reads the profile. On a server it is the file as committed at `version` (or at what is
/// checked out), so the steps and the profile that describes them come from the same commit.
/// A file that is not committed yet is read from the working tree.
pub async fn load(pool: &DbPool, cluster: &Cluster, version: Option<&str>) -> Result<LoadedProfile, String> {
    let repo = cluster
        .repo_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .ok_or("This cluster has no repository path, so it has no profile")?;
    let path = cluster.profile_path.as_str();
    if let Some(version) = version {
        valid_version(version)?;
    }
    let executor = Executor::for_cluster(pool, cluster).await?;

    if executor.is_local() && version.is_none() {
        let file = expand_home(repo).join(path);
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        return Ok(LoadedProfile {
            profile: Profile::parse(&text)?,
            source: file.display().to_string(),
        });
    }

    let reference = version.unwrap_or("HEAD");
    let repo_arg = executor.path(repo);
    let committed = executor
        .run(&format!(
            "git -C {repo_arg} show {}",
            shell_quote(&format!("{reference}:{path}"))
        ))
        .await?;
    if committed.ok {
        return Ok(LoadedProfile {
            profile: Profile::parse(&committed.stdout)?,
            source: format!("{}: {path} at {reference}", executor.describe()),
        });
    }

    let working_tree = executor
        .run(&format!("cat {repo_arg}/{}", shell_quote(path)))
        .await?;
    if !working_tree.ok {
        return Err(format!(
            "No profile at {repo}/{path} on {}: {}",
            executor.describe(),
            working_tree.stderr.trim()
        ));
    }
    Ok(LoadedProfile {
        profile: Profile::parse(&working_tree.stdout)?,
        source: format!("{}: {path} (not committed at {reference})", executor.describe()),
    })
}

#[tauri::command]
pub async fn get_profile(
    pool: State<'_, DbPool>,
    cluster_id: String,
    version: Option<String>,
) -> CmdResult<LoadedProfile> {
    let cluster = repository::find(pool.inner(), &cluster_id).await?;
    load(pool.inner(), &cluster, version.as_deref()).await
}
