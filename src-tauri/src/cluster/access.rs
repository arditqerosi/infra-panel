//! Through which servers the app reaches a cluster, and from which one it deploys.

use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::repository;
use crate::cluster::service::{ensure_writable, SharedClusterManager};
use crate::cluster::setup::network::Role;
use crate::cluster::setup::repository as setups;
use crate::db::DbPool;
use crate::error::CmdResult;
use crate::pipeline::executor::Executor;
use crate::server::model::Server;
use crate::server::security::{Finding, Level};
use crate::server::service as servers;
use serde::Serialize;
use std::collections::BTreeSet;
use std::time::Duration;
use tauri::State;

const ANSWER_WITHIN: Duration = Duration::from_secs(15);

/// The first choice, then the other control servers when the app made the cluster, then what the
/// person added.
pub async fn ways_in(pool: &DbPool, cluster: &Cluster) -> Result<Vec<Server>, String> {
    let first = cluster.server_id.clone().ok_or("This cluster has no server to tunnel through")?;
    let made = setups::find(pool, cluster.connection_id()).await?.map(|setup| setup.nodes).unwrap_or_default();
    // Another kubeconfig than the one of k3s is only known to be on the servers that were named.
    let own = cluster.remote_kubeconfig_path.as_deref() == Some(crate::cluster::setup::config::KUBECONFIG);
    let controls = made.into_iter().filter(|node| own && node.role == Role::Control).map(|node| node.server_id);
    let mut found = vec![servers::find(pool, &first).await?];
    for id in controls.chain(cluster.more_server_list()) {
        if found.iter().any(|server| server.id == id) {
            continue;
        }
        // One that was deleted from the app is no way in any more.
        if let Ok(server) = servers::find(pool, &id).await {
            found.push(server);
        }
    }
    Ok(found)
}

#[derive(Debug, Serialize)]
pub struct WayIn {
    pub server_id: String,
    pub server: String,
    /// The first choice. It does not answer when it is another one. Deploys run there.
    pub first: String,
}

/// None without a tunnel, or when the app is not connected.
#[tauri::command]
pub async fn cluster_way_in(clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<Option<WayIn>> {
    let conn = clusters.connected(&cluster_id).await;
    Ok(conn.as_ref().and_then(|c| c.through()).map(|(now, first)| WayIn { server_id: now.id.clone(), server: now.name.clone(), first: first.name.clone() }))
}

/// What git tells about the folder: the address of its origin, then the files that are not in git.
/// Whole folders come as one line, so `node_modules` is not thousands.
fn look_script(folder: &str) -> String {
    format!("cd {folder} 2>/dev/null || {{ echo no-folder; exit 0; }}; git rev-parse --git-dir >/dev/null 2>&1 || {{ echo no-git; exit 0; }}; echo found; git config --get remote.origin.url || echo; git ls-files -o -i --exclude-standard --directory | head -n 500")
}

#[derive(Debug, PartialEq)]
enum Folder {
    Missing,
    NoGit,
    Found { origin: String, ignored: BTreeSet<String> },
}

/// Without a user, a password or a token that somebody put into the address.
fn repository_of(origin: &str) -> String {
    let address = origin.trim().trim_end_matches('/').trim_end_matches(".git");
    let address = address.split_once("://").map_or(address, |(_, rest)| rest);
    let address = address.rsplit_once('@').map_or(address, |(_, rest)| rest);
    address.replacen(':', "/", 1).to_lowercase()
}

fn read_folder(text: &str) -> Folder {
    let mut lines = text.lines();
    match lines.next() {
        Some("found") => Folder::Found { origin: repository_of(lines.next().unwrap_or_default()), ignored: lines.map(str::to_string).collect() },
        Some("no-git") => Folder::NoGit,
        _ => Folder::Missing,
    }
}

async fn look_at(pool: &DbPool, cluster: &Cluster, server_id: &str, folder: &str) -> Result<Folder, String> {
    let there = Cluster { server_id: Some(server_id.to_string()), ..cluster.clone() };
    let executor = Executor::for_cluster(pool, &there).await?;
    let output = tokio::time::timeout(ANSWER_WITHIN, executor.run(&look_script(&executor.path(folder)))).await.map_err(|_| "It does not answer".to_string())??;
    Ok(read_folder(&output.stdout))
}

fn compare(folder: &str, to: &str, from: &str, new: &Folder, old: Result<Folder, String>) -> Vec<Finding> {
    let say = |level, title: &str, detail: String, items| Finding { level, title: title.to_string(), detail, items };
    let Folder::Found { origin, ignored } = new else {
        let detail = if *new == Folder::NoGit {
            format!("{folder} on {to} is no git repository, or git is not installed there.")
        } else {
            format!("{folder} is missing on {to}. Clone the repository there first, to the same place.")
        };
        return vec![say(Level::Bad, "The repository", detail, Vec::new())];
    };
    let mut findings = Vec::new();
    match old {
        Ok(Folder::Found { origin: old, .. }) if old != *origin => {
            findings.push(say(Level::Bad, "The repository", format!("{folder} on {to} is a clone of another repository than on {from}."), Vec::new()));
        }
        Ok(Folder::Found { ignored: old, .. }) => {
            findings.push(say(Level::Fine, "The repository", format!("{folder} is on {to}."), Vec::new()));
            let missing: Vec<String> = old.difference(ignored).cloned().collect();
            findings.push(if missing.is_empty() {
                say(Level::Fine, "Files that are not in git", format!("What {from} has, {to} has too. Only the names were compared."), missing)
            } else {
                say(Level::Warning, "Files that are not in git", format!("They are on {from} and not on {to}. Secrets often are among them: copy what the deploy needs."), missing)
            });
        }
        _ => {
            findings.push(say(Level::Fine, "The repository", format!("{folder} is on {to}."), Vec::new()));
            findings.push(say(Level::Unknown, "Files that are not in git", format!("{from} cannot be asked, so nothing can be compared. These are on {to}. Look whether the secrets of the deploy are among them."), ignored.iter().cloned().collect()));
        }
    }
    findings
}

/// Whether deploys would work from this server. It changes nothing.
pub async fn ready_to_deploy(pool: &DbPool, cluster: &Cluster, server_id: &str) -> Result<Vec<Finding>, String> {
    let Some(folder) = cluster.repo_path.as_deref().filter(|p| !p.is_empty()) else { return Ok(Vec::new()) };
    let first = cluster.server_id.as_deref().ok_or("This cluster has no server")?;
    let (to, from) = (servers::find(pool, server_id).await?, servers::find(pool, first).await?);
    let (new, old) = tokio::join!(look_at(pool, cluster, server_id, folder), look_at(pool, cluster, first, folder));
    Ok(match new {
        Ok(new) => compare(folder, &to.name, &from.name, &new, old),
        Err(why) => vec![Finding { level: Level::Bad, title: "The server".to_string(), detail: format!("{}: {why}", to.name), items: Vec::new() }],
    })
}

/// The cluster and all its projects, also when a project is given: they are reached in one way.
async fn same_connection(pool: &DbPool, id: &str) -> Result<Vec<Cluster>, String> {
    let owner = repository::find(pool, repository::find(pool, id).await?.connection_id()).await?;
    let projects = repository::projects_of(pool, &owner.id).await?;
    Ok(std::iter::once(owner).chain(projects).collect())
}

/// The same for the cluster and each of its projects: they all deploy from there.
pub async fn all_ready_to_deploy(pool: &DbPool, cluster_id: &str, server_id: &str) -> Result<Vec<Finding>, String> {
    let mut findings = Vec::new();
    for entry in same_connection(pool, cluster_id).await? {
        let found = ready_to_deploy(pool, &entry, server_id).await?;
        findings.extend(found.into_iter().map(|one| match entry.part_of {
            Some(_) => Finding { title: format!("{}: {}", entry.name, one.title), ..one },
            None => one,
        }));
    }
    Ok(findings)
}

/// After the servers changed: the next call to the cluster, or to one of its projects, connects again.
pub async fn connect_again(pool: &DbPool, clusters: &SharedClusterManager, watches: &crate::k8s::watch::SharedWatchManager, cluster_id: &str) {
    for entry in same_connection(pool, cluster_id).await.unwrap_or_default() {
        watches.stop(&entry.id).await;
        clusters.disconnect(&entry.id).await;
    }
}

#[tauri::command]
pub async fn check_deploy_server(pool: State<'_, DbPool>, cluster_id: String, server_id: String) -> CmdResult<Vec<Finding>> {
    all_ready_to_deploy(pool.inner(), &cluster_id, &server_id).await
}

/// The person decides this: deploys, terminals and data actions then run on the other server.
/// The one before stays a way in.
#[tauri::command]
pub async fn change_deploy_server(pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, watches: State<'_, crate::k8s::watch::SharedWatchManager>, cluster_id: String, server_id: String) -> CmdResult<()> {
    let pool = pool.inner();
    ensure_writable(&repository::find(pool, &cluster_id).await?)?;
    let entries = same_connection(pool, &cluster_id).await?;
    let cluster = entries[0].clone();
    let changed = change_over(pool, cluster, &server_id).await;
    crate::audit::record(pool, "cluster", &cluster_id, "change-server", &server_id, None, &changed).await;
    changed?;
    for entry in entries {
        watches.stop(&entry.id).await;
        clusters.disconnect(&entry.id).await;
    }
    Ok(())
}

async fn change_over(pool: &DbPool, cluster: Cluster, server_id: &str) -> Result<(), String> {
    if cluster.access_kind != ACCESS_SSH_TUNNEL || !ways_in(pool, &cluster).await?.iter().any(|s| s.id == server_id) {
        return Err("The app does not reach the cluster through this server.".to_string());
    }
    let mut more: Vec<String> = cluster.server_id.iter().cloned().chain(cluster.more_server_list()).filter(|id| id != server_id).collect();
    more.dedup();
    repository::save(pool, &Cluster { server_id: Some(server_id.to_string()), more_servers: Some(more.join(",")), ..cluster }).await
}

#[cfg(test)]
#[path = "../../tests/unit/cluster/access.rs"]
mod tests;
