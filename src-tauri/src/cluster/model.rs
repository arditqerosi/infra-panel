use serde::{Deserialize, Serialize};
use sqlx::FromRow;

pub const ACCESS_KUBECONFIG: &str = "kubeconfig";
pub const ACCESS_SSH_TUNNEL: &str = "ssh_tunnel";

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Cluster {
    pub id: String,
    pub name: String,
    /// `kubeconfig` (a file on this machine) or `ssh_tunnel` (the API is reached through a server)
    pub access_kind: String,
    pub kubeconfig_path: Option<String>,
    pub context: Option<String>,
    pub server_id: Option<String>,
    /// `ssh_tunnel` only: a kubeconfig file read on the server at connect time. Empty = the
    /// kubeconfig saved in the keychain.
    pub remote_kubeconfig_path: Option<String>,
    /// `production`, `staging` or `local`
    pub environment: String,
    pub read_only: bool,
    /// Where the stack's repository is: on the server (`ssh_tunnel`) or on this machine.
    pub repo_path: Option<String>,
    pub profile_path: String,
    /// Comma-separated; empty = every namespace
    pub namespaces: Option<String>,
    /// Checked in the background from the start of the app.
    #[serde(default)]
    pub monitored: bool,
    /// `ssh_tunnel` only: servers to go through when `server_id` does not answer, comma-separated.
    #[serde(default)]
    pub more_servers: Option<String>,
    /// The cluster this is a project of. A project has its own repository, namespaces, deploys and
    /// backups, and is reached like its cluster: `repository::save` copies the connection.
    #[serde(default)]
    pub part_of: Option<String>,
    pub created_at: String,
}

fn parts(list: Option<&str>) -> Vec<String> {
    list.unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

impl Cluster {
    pub fn namespace_list(&self) -> Option<Vec<String>> {
        let list = parts(self.namespaces.as_deref());
        (!list.is_empty()).then_some(list)
    }

    /// Whose connection it is, and so whose kubeconfig and servers.
    pub fn connection_id(&self) -> &str {
        self.part_of.as_deref().unwrap_or(&self.id)
    }

    /// A project of `owner` is reached like it. `read_only` stays its own choice here: reading it from
    /// the database adds that of its cluster.
    pub fn reached_like(self, owner: &Cluster) -> Self {
        Self {
            access_kind: owner.access_kind.clone(),
            kubeconfig_path: owner.kubeconfig_path.clone(),
            context: owner.context.clone(),
            server_id: owner.server_id.clone(),
            remote_kubeconfig_path: owner.remote_kubeconfig_path.clone(),
            environment: owner.environment.clone(),
            more_servers: owner.more_servers.clone(),
            // Its cluster is watched, with everything in it.
            monitored: false,
            part_of: Some(owner.id.clone()),
            ..self
        }
    }

    pub fn more_server_list(&self) -> Vec<String> {
        parts(self.more_servers.as_deref())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveCluster {
    pub id: Option<String>,
    pub name: String,
    pub access_kind: String,
    pub kubeconfig_path: Option<String>,
    pub context: Option<String>,
    pub server_id: Option<String>,
    pub remote_kubeconfig_path: Option<String>,
    /// `ssh_tunnel` only: the kubeconfig text itself, saved in the keychain. Empty on update =
    /// keep the saved one.
    pub kubeconfig: Option<String>,
    pub environment: String,
    pub read_only: bool,
    pub repo_path: Option<String>,
    pub profile_path: Option<String>,
    pub namespaces: Option<String>,
    /// Not given = as it was; for a new cluster: only production.
    pub monitored: Option<bool>,
    pub more_servers: Option<String>,
    /// Only for a new one: a project of this cluster. How to reach it is then not asked.
    #[serde(default)]
    pub part_of: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClusterStatus {
    pub version: String,
    pub nodes: usize,
    pub api_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct KubeContext {
    pub name: String,
    pub cluster: String,
    pub current: bool,
}
