//! Copies and restores the state of a cluster on throwaway machines that `live_53` made.
//! `SETUP_DB`: its database. `STATE_ACTION`: copy, second, plan, put, prepare, use. `STATE_SERVER`: a new server.

use super::*;
use crate::server::service;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn show(steps: &[Step]) {
    for step in steps {
        println!("STEP {}|{}|{}", step.server, step.title, step.commands.replace('\n', " && "));
    }
}

#[tokio::test]
#[ignore = "needs throwaway machines"]
async fn live_54_copies_and_restores_the_state_of_a_cluster() {
    if env("SETUP_DB").is_empty() {
        return println!("skipped: SETUP_DB is not set");
    }
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(env("SETUP_DB"));
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    service::init(pool.clone());
    let root = std::path::PathBuf::from(env("SETUP_DB")).with_extension("backups");
    // Tests keep secrets in memory only, so the key of the copies is kept next to the database.
    let key_file = root.with_extension("state-key");
    let account = super::super::copy::key_account("live-53");
    if let Ok(key) = std::fs::read(&key_file) {
        secrets::set(&account, &key).unwrap();
    }
    let setup = cluster(&pool, "live-53").await.unwrap();
    let file = Place::Local(root.clone()).list(&folder_of("live-53")).await.unwrap().first().map(|b| b.file.clone()).unwrap_or_default();
    match env("STATE_ACTION").as_str() {
        "copy" => {
            copy_from_any(&pool, &root, &setup, Reason::Manual).await.unwrap();
            std::fs::write(&key_file, secrets::get(&account).unwrap().unwrap()).unwrap();
            let made = Place::Local(root.clone()).list(&folder_of("live-53")).await.unwrap().remove(0);
            let (about, state) = open(&root, "live-53", &made.file).await.unwrap();
            println!("COPY {} {} bytes, opened {} bytes, nodes {:?}", made.file, made.bytes, state.len(), about.nodes.iter().map(|n| &n.name).collect::<Vec<_>>());
        }
        "second" => {
            let to = Settings { copy_to: Some(env("STATE_SERVER")), ..Settings::default() };
            save(&pool, "live-53", &to).await.unwrap();
            copy_on(&pool, &root, "live-53").await.unwrap();
            let here = Place::Local(root.clone());
            let manual = here.list(&folder_of("live-53")).await.unwrap().into_iter().find(|b| b.reason == "manual").unwrap();
            here.delete(&folder_of("live-53"), SERVICE, NAME, &manual.file).await.unwrap();
            println!("SECOND lost here, opened again from there: {} bytes", copy(&pool, &root, "live-53", &manual.file).await.unwrap().1.len());
        }
        "plan" => {
            let plan = plan(&pool, &root, &setup, &file).await.unwrap();
            println!("PLAN first {} silent {:?}", plan.first, plan.silent);
            show(&plan.steps);
        }
        "put" => println!("PUT {:?}", put(&pool, &root, &setup, &file).await),
        "prepare" => match prepare(&pool, &root, &setup, &file, &env("STATE_SERVER")).await {
            Err(why) => println!("PREPARE refused: {why}"),
            Ok(prepared) => {
                println!("PREPARE silent {:?} findings {:?}", prepared.silent, prepared.findings);
                show(&prepared.steps);
            }
        },
        "use" => println!("USE {:?}", use_it(&pool, &root, &setup, &file, &env("STATE_SERVER")).await),
        other => panic!("unknown action {other}"),
    }
}
