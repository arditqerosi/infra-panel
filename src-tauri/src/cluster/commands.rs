use crate::cluster::model::{
    Cluster, ClusterStatus, KubeContext, SaveCluster, ACCESS_KUBECONFIG, ACCESS_SSH_TUNNEL,
};
use crate::cluster::repository;
use crate::cluster::service::{self, kubeconfig_account, SharedClusterManager};
use crate::cluster::setup;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::secrets;
use crate::tunnel::SharedTunnelManager;
use chrono::Utc;
use k8s_openapi::api::core::v1::{Namespace, Node};
use kube::api::ListParams;
use kube::Api;
use tauri::State;
use uuid::Uuid;

fn clean(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[tauri::command]
pub async fn list_clusters(pool: State<'_, DbPool>) -> CmdResult<Vec<Cluster>> {
    repository::list(pool.inner()).await
}

#[tauri::command]
pub async fn get_cluster(pool: State<'_, DbPool>, id: String) -> CmdResult<Cluster> {
    repository::find(pool.inner(), &id).await
}

#[tauri::command]
pub async fn save_cluster(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    watches: State<'_, crate::k8s::watch::SharedWatchManager>,
    monitor: State<'_, crate::health::watch::SharedClusterMonitor>,
    mut data: SaveCluster,
) -> CmdResult<Cluster> {
    if data.name.trim().is_empty() {
        return Err("A name is required".to_string());
    }
    let existing = match &data.id {
        Some(id) => Some(repository::find(pool.inner(), id).await?),
        None => None,
    };
    let part_of = match &existing {
        Some(cluster) => cluster.part_of.clone(),
        None => clean(data.part_of.take()),
    };
    if let Some(owner) = part_of {
        return save_project(pool.inner(), &clusters, &watches, &owner, existing, data).await;
    }
    if data.access_kind != ACCESS_KUBECONFIG && data.access_kind != ACCESS_SSH_TUNNEL {
        return Err("Unknown access kind".to_string());
    }
    if !["production", "staging", "local"].contains(&data.environment.as_str()) {
        return Err("Unknown environment".to_string());
    }

    let id = existing
        .as_ref()
        .map(|c| c.id.clone())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let remote_kubeconfig_path = clean(data.remote_kubeconfig_path);
    let kubeconfig = clean(data.kubeconfig);
    if data.access_kind == ACCESS_SSH_TUNNEL {
        if clean(data.server_id.clone()).is_none() {
            return Err("Pick the server to tunnel through".to_string());
        }
        let saved = matches!(secrets::get(&kubeconfig_account(&id)), Ok(Some(_)));
        if remote_kubeconfig_path.is_none() && kubeconfig.is_none() && !saved {
            return Err(
                "Paste a kubeconfig, or give the path of one on the server".to_string(),
            );
        }
    }
    if let Some(text) = &kubeconfig {
        kube::config::Kubeconfig::from_yaml(text).map_err(|e| format!("Bad kubeconfig: {e}"))?;
        secrets::set(&kubeconfig_account(&id), text.as_bytes())?;
    }

    let monitored = data
        .monitored
        .or(existing.as_ref().map(|c| c.monitored))
        .unwrap_or(data.environment == "production");
    let over_ssh = data.access_kind == ACCESS_SSH_TUNNEL;
    let cluster = Cluster {
        id: id.clone(),
        name: data.name.trim().to_string(),
        access_kind: data.access_kind,
        kubeconfig_path: clean(data.kubeconfig_path),
        // Left over from a local kubeconfig: the form does not show it for a server.
        context: clean(data.context).filter(|_| !over_ssh),
        server_id: clean(data.server_id),
        remote_kubeconfig_path,
        environment: data.environment,
        read_only: data.read_only,
        repo_path: clean(data.repo_path),
        profile_path: clean(data.profile_path).unwrap_or_else(|| "infra/panel.yaml".to_string()),
        namespaces: clean(data.namespaces),
        monitored,
        more_servers: clean(data.more_servers).filter(|_| over_ssh),
        part_of: None,
        created_at: existing
            .map(|c| c.created_at)
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
    };

    repository::save(pool.inner(), &cluster).await?;

    // Settings changed: the next call connects again with the new ones.
    for project in repository::projects_of(pool.inner(), &id).await? {
        watches.stop(&project.id).await;
        clusters.disconnect(&project.id).await;
    }
    watches.stop(&id).await;
    clusters.disconnect(&id).await;
    monitor.look_again(&id).await;
    Ok(cluster)
}

/// Two projects must not take the same namespace: a deploy of one would change the other.
fn free_namespaces(wanted: &Cluster, others: &[Cluster]) -> Result<(), String> {
    let wanted_list = wanted.namespace_list().ok_or("Give the namespace of the project")?;
    for other in others.iter().filter(|other| other.id != wanted.id) {
        if let Some(taken) = other.namespace_list().unwrap_or_default().into_iter().find(|n| wanted_list.contains(n)) {
            return Err(format!("The namespace {taken} belongs to the project {}", other.name));
        }
    }
    Ok(())
}

async fn save_project(
    pool: &DbPool,
    clusters: &SharedClusterManager,
    watches: &crate::k8s::watch::SharedWatchManager,
    owner: &str,
    existing: Option<Cluster>,
    data: SaveCluster,
) -> CmdResult<Cluster> {
    let owner = repository::find(pool, owner).await?;
    if owner.part_of.is_some() {
        return Err(format!("{} is a project itself", owner.name));
    }
    let project = Cluster {
        id: existing.as_ref().map_or_else(|| Uuid::new_v4().to_string(), |c| c.id.clone()),
        name: data.name.trim().to_string(),
        read_only: match &existing {
            // The form shows that of the cluster then.
            Some(old) if owner.read_only => repository::own_read_only(pool, &old.id).await?,
            _ => data.read_only,
        },
        repo_path: clean(data.repo_path),
        profile_path: clean(data.profile_path).unwrap_or_else(|| "infra/panel.yaml".to_string()),
        namespaces: clean(data.namespaces),
        created_at: existing.map_or_else(|| Utc::now().to_rfc3339(), |c| c.created_at),
        ..owner.clone()
    }
    .reached_like(&owner);
    free_namespaces(&project, &repository::projects_of(pool, &owner.id).await?)?;
    repository::save(pool, &project).await?;
    watches.stop(&project.id).await;
    clusters.disconnect(&project.id).await;
    Ok(project)
}

#[tauri::command]
pub async fn delete_cluster(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    tunnels: State<'_, SharedTunnelManager>,
    watches: State<'_, crate::k8s::watch::SharedWatchManager>,
    id: String,
) -> CmdResult<()> {
    if setup::repository::change_of(pool.inner(), &id).await?.is_some() {
        return Err("The servers of this cluster are being changed. Finish that first.".to_string());
    }
    let mut ids: Vec<String> = repository::projects_of(pool.inner(), &id).await?.into_iter().map(|p| p.id).collect();
    ids.push(id.clone());
    for id in &ids {
        watches.stop(id).await;
        tunnels.close_scope(id).await;
        clusters.disconnect(id).await;
    }
    sqlx::query("DELETE FROM clusters WHERE id = ?")
        .bind(&id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    setup::repository::delete(pool.inner(), &id).await?;
    let _ = secrets::delete(&kubeconfig_account(&id));
    let _ = secrets::delete(&setup::token_account(&id));
    let _ = secrets::delete(&crate::backup::state::key_account(&id));
    for id in &ids {
        for suffix in ["registry", "errors-token"] {
            let _ = secrets::delete(&format!("cluster:{id}:{suffix}"));
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn disconnect_cluster(
    clusters: State<'_, SharedClusterManager>,
    tunnels: State<'_, SharedTunnelManager>,
    watches: State<'_, crate::k8s::watch::SharedWatchManager>,
    id: String,
) -> CmdResult<()> {
    watches.stop(&id).await;
    tunnels.close_scope(&id).await;
    clusters.disconnect(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn test_cluster(pool: State<'_, DbPool>, id: String) -> CmdResult<ClusterStatus> {
    let cluster = repository::find(pool.inner(), &id).await?;
    let conn = service::connect_once(pool.inner(), cluster).await?;
    let version = conn.client.apiserver_version().await.map_err(map_err)?;
    let nodes = Api::<Node>::all(conn.client.clone())
        .list(&ListParams::default())
        .await
        .map(|list| list.items.len())
        .unwrap_or(0);
    Ok(ClusterStatus {
        version: version.git_version,
        nodes,
        api_url: conn.api_url.clone(),
    })
}

#[tauri::command]
pub async fn list_kube_contexts(path: Option<String>) -> CmdResult<Vec<KubeContext>> {
    let kubeconfig = service::read_kubeconfig(path.as_deref())?;
    let current = kubeconfig.current_context.clone().unwrap_or_default();
    Ok(kubeconfig
        .contexts
        .into_iter()
        .map(|named| KubeContext {
            current: named.name == current,
            cluster: named.context.map(|c| c.cluster).unwrap_or_default(),
            name: named.name,
        })
        .collect())
}

#[tauri::command]
pub async fn cluster_namespaces(
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    id: String,
) -> CmdResult<Vec<String>> {
    let conn = clusters.get(pool.inner(), &id).await?;
    let list = Api::<Namespace>::all(conn.client.clone())
        .list(&ListParams::default())
        .await
        .map_err(map_err)?;
    Ok(list
        .items
        .into_iter()
        .filter_map(|ns| ns.metadata.name)
        .collect())
}

#[tauri::command]
pub async fn secret_store_available() -> CmdResult<bool> {
    Ok(tokio::task::spawn_blocking(secrets::available)
        .await
        .unwrap_or(false))
}

#[cfg(test)]
#[path = "../../tests/unit/cluster/projects.rs"]
mod tests;
