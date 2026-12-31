//! Tests against a real cluster. They are ignored by default; run them with
//!
//!   PANEL_TEST_CONTEXT=k3d-platform cargo test --lib live_ -- --ignored --test-threads=1
//!
//! Reads use whatever runs in the cluster. Everything that changes something works in its own
//! namespace, `panel-test`, which the last test removes.

mod backups;
mod changes;
mod compose;
mod env_files;
mod previews;
mod projects;
mod reads;
mod servers;

use crate::cluster::model::Cluster;
use crate::cluster::service::{connect_once, ClusterConn};
use crate::db::DbPool;
use crate::events::testing::Collector;
use crate::events::Emitter;
use crate::k8s::portforward::ServiceRef;
use crate::k8s::watch::WatchManager;
use crate::k8s::{actions, autoscale, config, configmap, http, lease};
use crate::runtime::kube::KubeRuntime;
use crate::runtime::model::{LogTarget, ShellTarget};
use crate::runtime::shell::ShellInput;
use crate::runtime::Runtime;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Namespace;
use kube::api::{DeleteParams, Patch, PatchParams};
use kube::Api;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const TEST_NAMESPACE: &str = "panel-test";

pub async fn pool() -> DbPool {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    pool
}

pub fn cluster() -> Cluster {
    Cluster {
        id: "live".into(),
        name: "live".into(),
        access_kind: "kubeconfig".into(),
        // PANEL_TEST_KUBECONFIG: another identity (the panel's own service account) to prove
        // deploy/panel-rbac.yaml grants enough.
        kubeconfig_path: std::env::var("PANEL_TEST_KUBECONFIG").ok(),
        context: std::env::var("PANEL_TEST_CONTEXT").ok(),
        server_id: None,
        remote_kubeconfig_path: None,
        environment: "local".into(),
        read_only: false,
        repo_path: None,
        profile_path: "infra/panel.yaml".into(),
        namespaces: None,
        monitored: false,
        more_servers: None,
        part_of: None,
        created_at: String::new(),
    }
}

pub async fn conn() -> Arc<ClusterConn> {
    Arc::new(connect_once(&pool().await, cluster()).await.unwrap())
}

async fn apply<K>(api: &Api<K>, name: &str, yaml: &str)
where
    K: kube::Resource + Clone + serde::de::DeserializeOwned + serde::Serialize + std::fmt::Debug,
{
    let object: K = serde_norway::from_str(yaml).unwrap();
    api.patch(name, &PatchParams::apply("panel-test").force(), &Patch::Apply(&object))
        .await
        .unwrap();
}

async fn until<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..120 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("timed out waiting for {what}");
}

fn shell_output(collector: &Collector, session: &str) -> String {
    let bytes: Vec<u8> = collector
        .named(&format!("pty-output-{session}"))
        .iter()
        .flat_map(|chunk| chunk.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect::<Vec<u8>>())
        .collect();
    String::from_utf8_lossy(&bytes).to_string()
}

/// The key server of `live_30`, as a row of a fresh database.
pub async fn docker_server(pool: &crate::db::DbPool) -> Option<crate::server::Server> {
    let var = |name: &str| std::env::var(format!("PANEL_TEST_DOCKER_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user)) = (var("PORT"), var("KEY"), var("USER")) else {
        println!("PANEL_TEST_DOCKER_SSH_* not set: skipped");
        return None;
    };
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('live-docker', 'docker', '127.0.0.1', ?, ?, 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(user)
        .bind(std::fs::read(key).unwrap())
        .execute(pool)
        .await
        .unwrap();
    Some(crate::server::service::find(pool, "live-docker").await.unwrap())
}
