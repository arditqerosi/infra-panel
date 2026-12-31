use super::model::{EnvFiles, Places};
use super::service::{check_target, generate, Change, Files};
use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::repository;
use crate::cluster::service::{ensure_confirmed, ensure_writable, SharedClusterManager};
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::k8s::lease;
use crate::pipeline::executor::Executor;
use crate::pipeline::run::{hold_deploys, SharedPipelineRegistry};
use crate::profile;
use crate::profile::model::{Lock, SecretFolder};
use tauri::State;

/// Where the files of one row are: a project has its own repository.
struct Home {
    executor: Executor,
    repo: String,
    secrets: SecretFolder,
    lock: Option<Lock>,
}

impl Home {
    async fn of(pool: &DbPool, cluster: &Cluster) -> Result<Self, String> {
        let profile = profile::load(pool, cluster, None).await?.profile;
        let secrets = profile.secrets.ok_or("The profile has no `secrets`, so the app does not know the folder")?;
        let lock = profile.pipeline.and_then(|pipeline| pipeline.lock);
        let repo = cluster.repo_path.clone().ok_or("This cluster has no repository path")?;
        Ok(Self { executor: Executor::for_cluster(pool, cluster).await?, repo, secrets, lock })
    }

    fn files(&self) -> Files<'_> {
        Files { executor: &self.executor, repo: &self.repo, secrets: &self.secrets }
    }
}

#[tauri::command]
pub async fn list_env_files(pool: State<'_, DbPool>, cluster_id: String) -> CmdResult<EnvFiles> {
    let cluster = repository::find(pool.inner(), &cluster_id).await?;
    Home::of(pool.inner(), &cluster).await?.files().list().await
}

pub(crate) async fn show(pool: &DbPool, cluster_id: &str, file: &str, name: &str) -> Result<String, String> {
    let cluster = repository::find(pool, cluster_id).await?;
    ensure_writable(&cluster)?;
    check_target(file, name)?;
    let result = async { Home::of(pool, &cluster).await?.files().show(file, name).await }.await;
    audit::record(pool, "cluster", cluster_id, "secret shown", &format!("{file} {name}"), None, &result).await;
    result
}

/// The value of one name, after the person asked to see it.
#[tauri::command]
pub async fn show_env_value(pool: State<'_, DbPool>, cluster_id: String, file: String, name: String) -> CmdResult<String> {
    show(pool.inner(), &cluster_id, &file, &name).await
}

#[tauri::command]
pub async fn env_value_places(pool: State<'_, DbPool>, cluster_id: String, file: String, name: String) -> CmdResult<Places> {
    let cluster = repository::find(pool.inner(), &cluster_id).await?;
    ensure_writable(&cluster)?;
    Home::of(pool.inner(), &cluster).await?.files().places(&file, &name).await
}

pub(crate) async fn set(
    pool: &DbPool,
    clusters: &SharedClusterManager,
    runs: &SharedPipelineRegistry,
    cluster_id: &str,
    change: &Change<'_>,
    value: Option<&str>,
    confirmed: &str,
) -> Result<(), String> {
    let cluster = repository::find(pool, cluster_id).await?;
    ensure_writable(&cluster)?;
    check_target(change.file, change.name)?;
    if change.replace {
        ensure_confirmed(&cluster, change.name, confirmed)?;
    }
    let result = async {
        let home = Home::of(pool, &cluster).await?;
        // A deploy reads these files. The cluster knows also of one that somebody else runs.
        let conn = clusters.get(pool, cluster_id).await?;
        // `hold_deploys` leaves out a lock whose profile it could not read. This one was read.
        if let Some(lock) = &home.lock {
            if let Some(held) = lease::status(&conn.client, &lock.namespace, &lock.name).await?.filter(|held| !held.expired) {
                return Err(format!("{} deploys {} now", held.holder, cluster.name));
            }
        }
        let held = hold_deploys(pool, &conn, runs).await?;
        let result = match value {
            Some(value) => home.files().put(change, value).await,
            None => home.files().put(change, &generate()).await,
        };
        held.release().await;
        result
    }
    .await;
    let action = if change.replace { "secret replaced" } else { "secret set" };
    let how = value.is_none().then(|| "generated".to_string());
    audit::record(pool, "cluster", cluster_id, action, &format!("{} {}", change.file, change.name), how, &result).await;
    result
}

/// Without a `value` a random one is made, which the screen does not get.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_env_value(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    file: String,
    name: String,
    value: Option<String>,
    seen: String,
    replace: bool,
    confirmed: String,
) -> CmdResult<()> {
    let change = Change { file: &file, name: &name, seen: &seen, replace };
    set(pool.inner(), clusters.inner(), runs.inner(), &cluster_id, &change, value.as_deref(), &confirmed).await
}

#[cfg(test)]
#[path = "../../tests/unit/env_files/commands.rs"]
mod tests;
