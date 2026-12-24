//! One interface over whatever runs the containers. Screens and commands talk to `Runtime`;
//! Kubernetes and Docker Compose are two implementations of it.

pub mod commands;
pub mod compose;
pub mod kube;
pub mod model;
pub mod shell;
pub mod terminal;

use crate::events::Emitter;
use async_trait::async_trait;
use model::{LogTarget, MetricsSnapshot, ShellTarget, Snapshot};
use shell::ShellHandle;
use tokio_util::sync::CancellationToken;

pub use commands::*;
pub use terminal::*;

#[async_trait]
pub trait Runtime: Send + Sync {
    /// Everything that runs, as it is now.
    async fn workloads(&self) -> Result<Snapshot, String>;

    /// Follows a log until `cancel` fires, sending batches of lines to `event`.
    async fn logs(&self, target: LogTarget, emitter: Emitter, event: String, cancel: CancellationToken);

    /// An interactive shell inside one instance.
    async fn shell(&self, target: ShellTarget, emitter: Emitter, session_id: String) -> Result<ShellHandle, String>;

    async fn scale(&self, workload_id: &str, replicas: i32) -> Result<(), String>;

    async fn restart(&self, workload_id: &str) -> Result<(), String>;

    /// Current CPU and memory.
    async fn metrics(&self) -> Result<MetricsSnapshot, String>;
}
