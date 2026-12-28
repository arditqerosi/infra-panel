use super::commands::guide;
use crate::cluster::{repository as clusters, service::connect_once};
use crate::runtime::kube::KubeRuntime;

/// Reads the cluster that live_53 made. KEEP_KEY: `data:StatefulSet:shop/db`, or `outage` for the
/// whole report. KEEP_BACKUP: also backs it up.
#[tokio::test]
#[ignore = "needs throwaway machines: SETUP_DB, KEEP_KEY"]
async fn live_56_tells_how_to_keep_a_database_alive() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    if env("KEEP_KEY").is_empty() {
        return println!("skipped: KEEP_KEY is not set");
    }
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(env("SETUP_DB"));
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    crate::server::service::init(pool.clone());
    let conn = connect_once(&pool, clusters::find(&pool, "live-53").await.unwrap()).await.unwrap();
    let folder = std::path::PathBuf::from(env("SETUP_DB")).with_extension("backups");
    if env("KEEP_KEY") == "outage" {
        let (inputs, errors) = KubeRuntime { client: conn.client.clone(), namespaces: conn.cluster.namespace_list() }.inputs().await;
        let report = crate::k8s::outage::look(&pool, &conn, &inputs, errors, &folder).await.unwrap();
        return println!("KEEP {}", serde_json::to_string_pretty(&report).unwrap());
    }
    let found = guide(&pool, &conn, &folder, &env("KEEP_KEY")).await.unwrap();
    println!("KEEP {}", serde_json::to_string_pretty(&found).unwrap());
    if !env("KEEP_BACKUP").is_empty() {
        let made = crate::backup::cluster::dump_volumes(&conn.client, &folder, &conn.cluster, &found.claims).await.unwrap();
        println!("BACKUP {made:?}");
    }
    if let Some(steps) = found.postgres {
        println!("LINES\n{}", steps.lines);
    }
}
