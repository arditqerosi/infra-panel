use super::free::{free, out_of_service};
use super::plan::plan;
use crate::cluster::{repository as clusters, service::connect_once};

/// Goes on with the cluster that live_53 made, after one of its machines was switched off.
/// GONE_ACTION: plan, free, free-empty, back, or out (only the taint). GONE_NODE: the name of the node.
#[tokio::test]
#[ignore = "needs throwaway machines: SETUP_DB, GONE_ACTION, GONE_NODE"]
async fn live_55_gives_up_a_dead_server() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    if env("GONE_ACTION").is_empty() {
        return println!("skipped: GONE_ACTION is not set");
    }
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(env("SETUP_DB"));
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    crate::server::service::init(pool.clone());
    let conn = connect_once(&pool, clusters::find(&pool, "live-53").await.unwrap()).await.unwrap();
    let folder = std::path::PathBuf::from(env("SETUP_DB")).with_extension("backups");
    let (node, started) = (env("GONE_NODE"), std::time::Instant::now());
    let told = match env("GONE_ACTION").as_str() {
        "plan" => serde_json::to_string(&plan(&pool, &conn, &folder, &node).await.unwrap()).unwrap(),
        "out" => format!("{:?}", out_of_service(&conn.client, &node, true).await),
        "back" => format!("{:?}", out_of_service(&conn.client, &node, false).await),
        action => match plan(&pool, &conn, &folder, &node).await.unwrap().refused {
            Some(why) => format!("refused: {why}"),
            None => format!("{:?}", free(&pool, &conn, &node, action == "free-empty").await),
        },
    };
    println!("GONE {} after {} s: {told}", env("GONE_ACTION"), started.elapsed().as_secs());
}
