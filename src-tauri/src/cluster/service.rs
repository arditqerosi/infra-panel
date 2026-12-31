use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::{access, repository};
use crate::db::DbPool;
use crate::secrets;
use crate::server::model::Server;
use crate::server::service as server_service;
use crate::ssh::shell_quote;
use crate::tunnel::{self, SshForwarder};
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::{Client, Config};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, OnceCell};
use tokio_util::sync::CancellationToken;

/// Only when there is another server to try.
const READ_WITHIN: Duration = Duration::from_secs(30);

pub fn kubeconfig_account(cluster_id: &str) -> String {
    format!("cluster:{cluster_id}:kubeconfig")
}

pub struct ClusterConn {
    pub cluster: Cluster,
    pub client: Client,
    /// Does not try again by itself. A disruption budget refuses an eviction with 429, and the other
    /// client would repeat that for minutes.
    pub client_once: Client,
    pub api_url: String,
    /// How others reach the API: the address in the kubeconfig, not our end of a tunnel.
    pub api: ApiAddress,
    /// The SSH tunnel the client talks through, when there is one, and what stops it.
    tunnel: Option<(CancellationToken, Arc<SshForwarder>)>,
}

#[derive(Clone)]
pub struct ApiAddress {
    pub url: String,
    /// The certificates (DER) that it is checked with.
    pub authority: Vec<Vec<u8>>,
    pub tls_server_name: Option<String>,
    pub unchecked: bool,
}

impl ApiAddress {
    fn of(config: &Config) -> Self {
        Self {
            url: config.cluster_url.to_string().trim_end_matches('/').to_string(),
            authority: config.root_cert.clone().unwrap_or_default(),
            tls_server_name: config.tls_server_name.clone(),
            unchecked: config.accept_invalid_certs,
        }
    }
}

impl ClusterConn {
    /// The server that the tunnel goes through now, and the one that is the first choice.
    pub fn through(&self) -> Option<(&Server, &Server)> {
        self.tunnel.as_ref().map(|(_, forwarder)| forwarder.through())
    }
}

impl Drop for ClusterConn {
    fn drop(&mut self) {
        if let Some((cancel, _)) = &self.tunnel {
            cancel.cancel();
        }
    }
}

#[derive(Default)]
pub struct ClusterManager {
    /// A cell per cluster: one that does not answer must not hold up the others.
    conns: Mutex<HashMap<String, Arc<OnceCell<Arc<ClusterConn>>>>>,
}

pub type SharedClusterManager = Arc<ClusterManager>;

impl ClusterManager {
    /// The open connection to a cluster, made on first use.
    pub async fn get(&self, pool: &DbPool, cluster_id: &str) -> Result<Arc<ClusterConn>, String> {
        let cell = self.conns.lock().await.entry(cluster_id.to_string()).or_default().clone();
        cell.get_or_try_init(|| async {
            let cluster = repository::find(pool, cluster_id).await?;
            connect(pool, cluster).await.map(Arc::new)
        })
        .await
        .cloned()
    }

    /// The connection when there already is one.
    pub async fn connected(&self, cluster_id: &str) -> Option<Arc<ClusterConn>> {
        self.conns.lock().await.get(cluster_id)?.get().cloned()
    }

    pub async fn disconnect(&self, cluster_id: &str) {
        self.conns.lock().await.remove(cluster_id);
    }
}

pub fn ensure_writable(cluster: &Cluster) -> Result<(), String> {
    if cluster.read_only {
        return Err(format!("{} is read-only in this panel", cluster.name));
    }
    Ok(())
}

/// A change to production asks for `name` to be typed.
pub fn ensure_confirmed(cluster: &Cluster, name: &str, typed: &str) -> Result<(), String> {
    if cluster.environment == "production" && typed != name {
        return Err(format!("Type {name} to change production"));
    }
    Ok(())
}

pub fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

pub fn default_kubeconfig_path() -> PathBuf {
    std::env::var("KUBECONFIG")
        .ok()
        .and_then(|value| value.split(if cfg!(windows) { ';' } else { ':' }).next().map(PathBuf::from))
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".kube").join("config"))
}

/// A kubeconfig that only names the context. kubectl takes `current-context` from the first file
/// in `KUBECONFIG`, so it talks to this cluster and the user's own file is not changed.
pub(crate) fn write_context_overlay(id: &str, context: &str) -> Result<PathBuf, String> {
    let path = std::env::temp_dir().join(format!("infra-panel-{id}.yaml"));
    let text = format!(
        "apiVersion: v1\nkind: Config\ncurrent-context: {}\n",
        serde_json::Value::from(context)
    );
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// `KUBECONFIG` for commands on this machine, so that `kubectl` talks to this cluster. The second
/// value is a file made for it, to delete when the commands have ended.
pub(crate) fn kubectl_files(cluster: &Cluster, id: &str) -> Result<(String, Option<PathBuf>), String> {
    let base = match cluster.kubeconfig_path.as_deref().filter(|p| !p.is_empty()) {
        Some(path) => expand_home(path),
        None => default_kubeconfig_path(),
    };
    let overlay = match cluster.context.as_deref().filter(|c| !c.is_empty()) {
        Some(context) => Some(write_context_overlay(id, context)?),
        None => None,
    };
    let files = std::env::join_paths(overlay.iter().chain(std::iter::once(&base))).map_err(|e| e.to_string())?;
    Ok((files.to_string_lossy().to_string(), overlay))
}

pub fn read_kubeconfig(path: Option<&str>) -> Result<Kubeconfig, String> {
    let path = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) => expand_home(path),
        None => default_kubeconfig_path(),
    };
    Kubeconfig::read_from(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// k3d writes `https://0.0.0.0:<port>`. `0.0.0.0` only works as a destination on some systems
/// (not on Windows), so the loopback address is used instead.
pub fn loopback_host(host: &str) -> &str {
    if host == "0.0.0.0" {
        "127.0.0.1"
    } else {
        host
    }
}

fn with_authority(uri: &http::Uri, host: &str, port: u16) -> Result<http::Uri, String> {
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    format!("{}://{host}:{port}", uri.scheme_str().unwrap_or("https"))
        .parse()
        .map_err(|e| format!("Bad API address: {e}"))
}

fn api_port(uri: &http::Uri) -> u16 {
    uri.port_u16()
        .unwrap_or(if uri.scheme_str() == Some("http") { 80 } else { 443 })
}

async fn read_kubeconfig_on(server: &Server, path: &str) -> Result<String, String> {
    let conn = server_service::ssh_connect(server).await?;
    let quoted = shell_quote(path);
    let output = conn.execute_full(&format!("cat {quoted} 2>/dev/null || sudo -n cat {quoted}")).await.map_err(|e| e.to_string())?;
    if output.status != 0 {
        return Err(format!("Could not read {path} on the server: {}", output.stderr.trim()));
    }
    Ok(output.stdout)
}

/// The kubeconfig from the first server that answers, and which one that is.
async fn read_from_first(servers: &[Server], path: &str) -> Result<(String, usize), String> {
    if let [only] = servers {
        return Ok((read_kubeconfig_on(only, path).await?, 0));
    }
    let mut missing = Vec::new();
    for (i, server) in servers.iter().enumerate() {
        let why = match tunnel::is_reached(server).await {
            Ok(()) => match tokio::time::timeout(READ_WITHIN, read_kubeconfig_on(server, path)).await {
                Ok(Ok(text)) => return Ok((text, i)),
                Ok(Err(why)) if tunnel::is_refusal(&why) => return Err(format!("{}: {why}", server.name)),
                Ok(Err(why)) => why,
                Err(_) => "no answer".to_string(),
            },
            Err(why) => why,
        };
        missing.push(format!("{}: {why}", server.name));
    }
    Err(missing.join("\n"))
}

async fn connect(pool: &DbPool, cluster: Cluster) -> Result<ClusterConn, String> {
    let options = KubeConfigOptions {
        context: cluster.context.clone().filter(|c| !c.is_empty()),
        ..Default::default()
    };

    let (mut config, api, tunnel) = if cluster.access_kind == ACCESS_SSH_TUNNEL {
        let servers = access::ways_in(pool, &cluster).await?;
        let (yaml, at) = match cluster.remote_kubeconfig_path.as_deref().filter(|p| !p.is_empty()) {
            Some(path) => read_from_first(&servers, path).await?,
            None => (secrets::get_string(&kubeconfig_account(cluster.connection_id()))?.ok_or("No kubeconfig saved for this cluster")?, 0),
        };

        let kubeconfig = Kubeconfig::from_yaml(&yaml).map_err(|e| format!("Bad kubeconfig: {e}"))?;
        let mut config = Config::from_custom_kubeconfig(kubeconfig, &options)
            .await
            .map_err(|e| format!("Bad kubeconfig: {e}"))?;

        // The address in the kubeconfig is the API as the server sees it.
        let remote_host = loopback_host(config.cluster_url.host().unwrap_or("127.0.0.1")).to_string();
        let remote_port = api_port(&config.cluster_url);

        let cancel = CancellationToken::new();
        let forwarder = Arc::new(SshForwarder::new(servers, at));
        // Fail now, with the SSH error, instead of at the first API call.
        forwarder.open(&remote_host, remote_port).await?;
        let local_port = tunnel::listen(
            0,
            tunnel::ssh_dial(forwarder.clone(), remote_host.clone(), remote_port),
            cancel.clone(),
            Arc::new(AtomicU64::new(0)),
            Arc::new(std::sync::Mutex::new(None)),
        )
        .await?;

        let api = ApiAddress::of(&config);
        // The certificate was issued for the address the server uses, not for our local port.
        if config.tls_server_name.is_none() {
            config.tls_server_name = Some(remote_host);
        }
        config.cluster_url = with_authority(&config.cluster_url, "127.0.0.1", local_port)?;
        (config, api, Some((cancel, forwarder)))
    } else {
        let kubeconfig = read_kubeconfig(cluster.kubeconfig_path.as_deref())?;
        let mut config = Config::from_custom_kubeconfig(kubeconfig, &options)
            .await
            .map_err(|e| format!("Bad kubeconfig: {e}"))?;
        let host = config.cluster_url.host().unwrap_or("").to_string();
        if host == "0.0.0.0" {
            let port = api_port(&config.cluster_url);
            config.cluster_url = with_authority(&config.cluster_url, loopback_host(&host), port)?;
        }
        let api = ApiAddress::of(&config);
        (config, api, None)
    };

    config.connect_timeout = Some(Duration::from_secs(10));
    let api_url = config.cluster_url.to_string();
    let build = |config: Config| Client::try_from(config).map_err(|e| format!("Could not build the client: {e}"));
    let client = build(config.clone())?;
    config.default_retry = false;
    let client_once = build(config)?;

    let conn = ClusterConn {
        cluster,
        client,
        client_once,
        api_url,
        api,
        tunnel,
    };
    tokio::time::timeout(Duration::from_secs(20), conn.client.apiserver_version())
        .await
        .map_err(|_| "The cluster did not answer in 20 s".to_string())?
        .map_err(|e| format!("The cluster refused the connection: {e}"))?;
    Ok(conn)
}

/// A connection that is not kept: used to test settings before they are saved or reused.
pub async fn connect_once(pool: &DbPool, cluster: Cluster) -> Result<ClusterConn, String> {
    connect(pool, cluster).await
}

#[cfg(test)]
#[path = "../../tests/unit/cluster/service.rs"]
mod tests;
