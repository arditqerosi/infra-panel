//! Local TCP listeners that carry connections somewhere the machine cannot reach directly:
//! through an SSH server (`direct-tcpip`) or into a cluster (Kubernetes port-forward).

use crate::server::model::Server;
use crate::server::service::ssh_session_long_lived;
use crate::ssh::SshSession;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// A dead server gives no answer at all, and there is another one to try.
const REACHED_WITHIN: Duration = Duration::from_secs(5);
/// Signing in, also through a jump server.
const SIGNED_IN_WITHIN: Duration = Duration::from_secs(30);
const OPENED_WITHIN: Duration = Duration::from_secs(10);
/// One that did not answer is not asked again for each connection that waits.
const LEFT_ALONE: Duration = Duration::from_secs(20);

/// The server answered and said no, or it is not the one it was. Going on to the next server
/// would hide that.
pub fn is_refusal(why: &str) -> bool {
    ["Authentication failed", "host key", "Bad kubeconfig", "No kubeconfig"].iter().any(|no| why.contains(no))
}

/// Whether anything answers at the server's address. Behind a jump server only signing in tells.
pub async fn is_reached(server: &Server) -> Result<(), String> {
    if server.jump_server_id.is_some() {
        return Ok(());
    }
    let reached = tokio::net::TcpStream::connect((server.host.as_str(), server.port as u16));
    tokio::time::timeout(REACHED_WITHIN, reached).await.map_err(|_| "no answer".to_string())?.map(|_| ()).map_err(|e| e.to_string())
}

struct Way {
    server: Server,
    session: Mutex<Option<Arc<SshSession>>>,
    silent_since: std::sync::Mutex<Option<Instant>>,
}

impl Way {
    async fn sign_in(&self, only: bool) -> Result<SshSession, String> {
        // With nothing else to try, waiting is better than giving up.
        if only {
            return ssh_session_long_lived(&self.server).await;
        }
        is_reached(&self.server).await?;
        tokio::time::timeout(SIGNED_IN_WITHIN, ssh_session_long_lived(&self.server)).await.map_err(|_| "no answer".to_string())?
    }

    async fn session(&self, fresh: bool, only: bool) -> Result<Arc<SshSession>, String> {
        let mut guard = self.session.lock().await;
        if let Some(session) = guard.as_ref().filter(|session| !fresh && !session.is_closed()) {
            return Ok(session.clone());
        }
        if !only && self.is_silent() {
            return Err("no answer".to_string());
        }
        *guard = None;
        let session = Arc::new(self.sign_in(only).await.inspect_err(|_| self.keeps_silent())?);
        *guard = Some(session.clone());
        Ok(session)
    }

    fn is_silent(&self) -> bool {
        self.silent_since.lock().unwrap().is_some_and(|at| at.elapsed() < LEFT_ALONE)
    }

    fn keeps_silent(&self) {
        *self.silent_since.lock().unwrap() = Some(Instant::now());
    }

    async fn open(&self, host: &str, port: u16, only: bool) -> Result<russh::ChannelStream<russh::client::Msg>, String> {
        let session = self.session(false, only).await?;
        if let Ok(Ok(stream)) = tokio::time::timeout(OPENED_WITHIN, session.open_direct_tcpip(host, port)).await {
            return Ok(stream);
        }
        // The session may have died without the handle knowing yet: one fresh attempt.
        let session = self.session(true, only).await?;
        match tokio::time::timeout(OPENED_WITHIN, session.open_direct_tcpip(host, port)).await {
            Ok(Ok(stream)) => Ok(stream),
            Ok(Err(e)) => Err(format!("SSH forward to {host}:{port} failed: {e}")),
            Err(_) => Err(format!("SSH forward to {host}:{port} failed: no answer")),
        }
    }
}

/// Keeps one SSH session for forwarding, and opens it again when it has died. When its server does
/// not answer, the next one is used, and stays in use.
pub struct SshForwarder {
    ways: Vec<Way>,
    now: AtomicUsize,
}

impl SshForwarder {
    /// `servers`: at least one, the first choice first. `at`: the one that is known to answer.
    pub fn new(servers: Vec<Server>, at: usize) -> Self {
        let way = |server| Way { server, session: Mutex::new(None), silent_since: std::sync::Mutex::new(None) };
        Self { ways: servers.into_iter().map(way).collect(), now: AtomicUsize::new(at) }
    }

    /// The server in use, and the first choice.
    pub fn through(&self) -> (&Server, &Server) {
        (&self.ways[self.now.load(Ordering::Relaxed)].server, &self.ways[0].server)
    }

    pub async fn open(&self, host: &str, port: u16) -> Result<russh::ChannelStream<russh::client::Msg>, String> {
        let (count, start) = (self.ways.len(), self.now.load(Ordering::Relaxed));
        if count == 1 {
            return self.ways[0].open(host, port, true).await;
        }
        let mut missing = Vec::new();
        for step in 0..count {
            let i = (start + step) % count;
            let way = &self.ways[i];
            match way.open(host, port, false).await {
                Ok(stream) => {
                    self.now.store(i, Ordering::Relaxed);
                    return Ok(stream);
                }
                Err(why) if is_refusal(&why) => return Err(format!("{}: {why}", way.server.name)),
                Err(why) => missing.push(format!("{}: {why}", way.server.name)),
            }
        }
        Err(missing.join("\n"))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TunnelInfo {
    pub id: String,
    /// The cluster or server the tunnel belongs to.
    pub scope_id: String,
    pub name: String,
    /// `ssh` or `kube`
    pub kind: String,
    pub target: String,
    pub local_port: u16,
    pub connections: u64,
    pub last_error: Option<String>,
    pub opened_at: String,
}

struct Entry {
    info: TunnelInfo,
    connections: Arc<AtomicU64>,
    last_error: Arc<std::sync::Mutex<Option<String>>>,
    cancel: CancellationToken,
}

#[derive(Default)]
pub struct TunnelManager {
    tunnels: Mutex<HashMap<String, Entry>>,
}

pub type SharedTunnelManager = Arc<TunnelManager>;

/// Anything a tunnel can copy bytes into.
pub trait Remote: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Remote for T {}

pub type Dial = Arc<
    dyn Fn() -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Box<dyn Remote>, String>> + Send>,
        > + Send
        + Sync,
>;

/// Binds `127.0.0.1:local_port` (0 = any free port) and serves it until `cancel` fires. Every
/// accepted connection gets its own remote stream from `dial`.
pub async fn listen(
    local_port: u16,
    dial: Dial,
    cancel: CancellationToken,
    connections: Arc<AtomicU64>,
    last_error: Arc<std::sync::Mutex<Option<String>>>,
) -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", local_port))
        .await
        .map_err(|e| format!("Could not listen on 127.0.0.1:{local_port}: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();

    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                _ = cancel.cancelled() => break,
                accepted = listener.accept() => accepted,
            };
            let Ok((mut local, _)) = accepted else { continue };
            let dial = dial.clone();
            let cancel = cancel.clone();
            let connections = connections.clone();
            let last_error = last_error.clone();
            tokio::spawn(async move {
                match dial().await {
                    Ok(mut remote) => {
                        connections.fetch_add(1, Ordering::Relaxed);
                        tokio::select! {
                            _ = cancel.cancelled() => {}
                            _ = tokio::io::copy_bidirectional(&mut local, &mut remote) => {}
                        }
                    }
                    Err(e) => {
                        *last_error.lock().unwrap() = Some(e);
                    }
                }
            });
        }
    });

    Ok(port)
}

pub fn ssh_dial(forwarder: Arc<SshForwarder>, host: String, port: u16) -> Dial {
    Arc::new(move || {
        let forwarder = forwarder.clone();
        let host = host.clone();
        Box::pin(async move {
            let stream = forwarder.open(&host, port).await?;
            Ok(Box::new(stream) as Box<dyn Remote>)
        })
    })
}

impl TunnelManager {
    pub async fn open(
        &self,
        scope_id: &str,
        name: &str,
        kind: &str,
        target: &str,
        local_port: u16,
        dial: Dial,
    ) -> Result<TunnelInfo, String> {
        let mut tunnels = self.tunnels.lock().await;
        if let Some(existing) = tunnels
            .values()
            .find(|t| t.info.scope_id == scope_id && t.info.target == target)
        {
            return Ok(existing.snapshot());
        }

        let cancel = CancellationToken::new();
        let connections = Arc::new(AtomicU64::new(0));
        let last_error = Arc::new(std::sync::Mutex::new(None));
        let port = listen(
            local_port,
            dial,
            cancel.clone(),
            connections.clone(),
            last_error.clone(),
        )
        .await?;

        let entry = Entry {
            info: TunnelInfo {
                id: uuid::Uuid::new_v4().to_string(),
                scope_id: scope_id.to_string(),
                name: name.to_string(),
                kind: kind.to_string(),
                target: target.to_string(),
                local_port: port,
                connections: 0,
                last_error: None,
                opened_at: chrono::Utc::now().to_rfc3339(),
            },
            connections,
            last_error,
            cancel,
        };
        let info = entry.snapshot();
        tunnels.insert(info.id.clone(), entry);
        Ok(info)
    }

    pub async fn list(&self, scope_id: Option<&str>) -> Vec<TunnelInfo> {
        let tunnels = self.tunnels.lock().await;
        let mut list: Vec<TunnelInfo> = tunnels
            .values()
            .filter(|t| scope_id.is_none_or(|id| t.info.scope_id == id))
            .map(Entry::snapshot)
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub async fn close(&self, id: &str) -> Option<TunnelInfo> {
        let entry = self.tunnels.lock().await.remove(id)?;
        entry.cancel.cancel();
        Some(entry.snapshot())
    }

    pub async fn close_scope(&self, scope_id: &str) {
        let mut tunnels = self.tunnels.lock().await;
        tunnels.retain(|_, entry| {
            if entry.info.scope_id == scope_id {
                entry.cancel.cancel();
                false
            } else {
                true
            }
        });
    }

}

impl Entry {
    fn snapshot(&self) -> TunnelInfo {
        let mut info = self.info.clone();
        info.connections = self.connections.load(Ordering::Relaxed);
        info.last_error = self.last_error.lock().unwrap().clone();
        info
    }
}

pub mod commands {
    use super::{SharedTunnelManager, TunnelInfo};
    use crate::audit;
    use crate::cluster::service::SharedClusterManager;
    use crate::db::DbPool;
    use crate::error::CmdResult;
    use crate::k8s::portforward::{self, ServiceRef};
    use tauri::State;

    /// Opens `127.0.0.1:<port>` towards a service inside the cluster. Asking again for the same
    /// service returns the tunnel that is already open.
    #[tauri::command]
    pub async fn open_tunnel(
        pool: State<'_, DbPool>,
        clusters: State<'_, SharedClusterManager>,
        tunnels: State<'_, SharedTunnelManager>,
        cluster_id: String,
        name: String,
        service: String,
        local_port: Option<u16>,
    ) -> CmdResult<TunnelInfo> {
        let target: ServiceRef = service.parse()?;
        let conn = clusters.get(pool.inner(), &cluster_id).await?;
        let result = async {
            // Fail here, with the reason, instead of on the first connection.
            portforward::open(&conn.client, &target).await?;
            tunnels
                .open(
                    &cluster_id,
                    &name,
                    "kube",
                    &target.to_string(),
                    local_port.unwrap_or(0),
                    portforward::dial(conn.client.clone(), target.clone()),
                )
                .await
        }
        .await;
        audit::record(
            pool.inner(),
            "cluster",
            &cluster_id,
            "open-tunnel",
            &target.to_string(),
            result.as_ref().ok().map(|info| format!("local_port={}", info.local_port)),
            &result.as_ref().map(|_| ()).map_err(Clone::clone),
        )
        .await;
        result
    }

    #[tauri::command]
    pub async fn list_tunnels(
        tunnels: State<'_, SharedTunnelManager>,
        scope_id: Option<String>,
    ) -> CmdResult<Vec<TunnelInfo>> {
        Ok(tunnels.list(scope_id.as_deref()).await)
    }

    #[tauri::command]
    pub async fn close_tunnel(
        pool: State<'_, DbPool>,
        tunnels: State<'_, SharedTunnelManager>,
        id: String,
    ) -> CmdResult<()> {
        if let Some(info) = tunnels.close(&id).await {
            audit::record(
                pool.inner(),
                "cluster",
                &info.scope_id,
                "close-tunnel",
                &info.target,
                None,
                &Ok::<(), String>(()),
            )
            .await;
        }
        Ok(())
    }
}

pub use commands::*;
