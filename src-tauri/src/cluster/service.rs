use crate::cluster::model::{Cluster, ACCESS_SSH_TUNNEL};
use crate::cluster::repository;
use crate::db::DbPool;
use crate::secrets;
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
    /// Stops the SSH tunnel the client talks through, when there is one.
    tunnel: Option<CancellationToken>,
}

impl Drop for ClusterConn {
    fn drop(&mut self) {
        if let Some(tunnel) = &self.tunnel {
            tunnel.cancel();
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

async fn connect(pool: &DbPool, cluster: Cluster) -> Result<ClusterConn, String> {
    let options = KubeConfigOptions {
        context: cluster.context.clone().filter(|c| !c.is_empty()),
        ..Default::default()
    };

    let (mut config, tunnel) = if cluster.access_kind == ACCESS_SSH_TUNNEL {
        let server_id = cluster
            .server_id
            .as_deref()
            .ok_or("This cluster has no server to tunnel through")?;
        let server = server_service::find(pool, server_id).await?;

        let yaml = match cluster.remote_kubeconfig_path.as_deref().filter(|p| !p.is_empty()) {
            Some(path) => {
                let conn = server_service::ssh_connect(&server).await?;
                let quoted = shell_quote(path);
                let output = conn
                    .execute_full(&format!("cat {quoted} 2>/dev/null || sudo -n cat {quoted}"))
                    .await
                    .map_err(|e| e.to_string())?;
                if output.status != 0 {
                    return Err(format!("Could not read {path} on the server: {}", output.stderr.trim()));
                }
                output.stdout
            }
            None => secrets::get_string(&kubeconfig_account(&cluster.id))?
                .ok_or("No kubeconfig saved for this cluster")?,
        };

        let kubeconfig = Kubeconfig::from_yaml(&yaml).map_err(|e| format!("Bad kubeconfig: {e}"))?;
        let mut config = Config::from_custom_kubeconfig(kubeconfig, &options)
            .await
            .map_err(|e| format!("Bad kubeconfig: {e}"))?;

        // The address in the kubeconfig is the API as the server sees it.
        let remote_host = loopback_host(config.cluster_url.host().unwrap_or("127.0.0.1")).to_string();
        let remote_port = api_port(&config.cluster_url);

        let cancel = CancellationToken::new();
        let forwarder = Arc::new(SshForwarder::new(server));
        // Fail now, with the SSH error, instead of at the first API call.
        forwarder.open(&remote_host, remote_port).await?;
        let local_port = tunnel::listen(
            0,
            tunnel::ssh_dial(forwarder, remote_host.clone(), remote_port),
            cancel.clone(),
            Arc::new(AtomicU64::new(0)),
            Arc::new(std::sync::Mutex::new(None)),
        )
        .await?;

        // The certificate was issued for the address the server uses, not for our local port.
        if config.tls_server_name.is_none() {
            config.tls_server_name = Some(remote_host);
        }
        config.cluster_url = with_authority(&config.cluster_url, "127.0.0.1", local_port)?;
        (config, Some(cancel))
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
        (config, None)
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
mod tests {
    use super::*;

    #[test]
    fn rewrites_the_any_address_to_loopback() {
        assert_eq!(loopback_host("0.0.0.0"), "127.0.0.1");
        assert_eq!(loopback_host("10.0.0.5"), "10.0.0.5");
        assert_eq!(loopback_host("k3s.internal"), "k3s.internal");
    }

    #[test]
    fn keeps_scheme_and_sets_host_and_port() {
        let uri: http::Uri = "https://0.0.0.0:61054".parse().unwrap();
        assert_eq!(
            with_authority(&uri, "127.0.0.1", 61054).unwrap().to_string(),
            "https://127.0.0.1:61054/"
        );
        assert_eq!(api_port(&"https://k3s.internal".parse().unwrap()), 443);
        assert_eq!(api_port(&"https://k3s.internal:6443".parse().unwrap()), 6443);
    }

    #[test]
    fn splits_the_namespace_list() {
        let mut cluster = sample();
        assert_eq!(cluster.namespace_list(), None);
        cluster.namespaces = Some(" platform, monitoring ,".to_string());
        assert_eq!(
            cluster.namespace_list(),
            Some(vec!["platform".to_string(), "monitoring".to_string()])
        );
    }

    #[test]
    fn read_only_clusters_refuse_writes() {
        let mut cluster = sample();
        assert!(ensure_writable(&cluster).is_ok());
        cluster.read_only = true;
        assert!(ensure_writable(&cluster).is_err());
    }

    pub fn sample() -> Cluster {
        Cluster {
            id: "c1".into(),
            name: "local".into(),
            access_kind: "kubeconfig".into(),
            kubeconfig_path: None,
            context: None,
            server_id: None,
            remote_kubeconfig_path: None,
            environment: "local".into(),
            read_only: false,
            repo_path: None,
            profile_path: "infra/panel.yaml".into(),
            namespaces: None,
            monitored: false,
            created_at: String::new(),
        }
    }
}
