use super::*;
use crate::vpn::model::tests::{device, gateway};

async fn pool() -> DbPool {
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s1', 'web-01', 'h', 'u', '')").execute(&pool).await.unwrap();
    pool
}

#[tokio::test]
async fn a_gateway_comes_back_as_it_was_saved() {
    let pool = pool().await;
    let saved = Gateway { routes: vec!["10.0.0.0/24".into()], open_ports: vec![5432], ..gateway() };
    insert(&pool, &saved).await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    assert_eq!(find(&pool, &saved.id).await.unwrap(), saved);
    assert_eq!(of_server(&pool, "s1").await.unwrap(), Some(saved.clone()));
    assert!(insert(&pool, &Gateway { id: "other".into(), ..saved }).await.is_err(), "one gateway for each server");
}

#[tokio::test]
async fn what_was_cut_off_is_told_at_the_next_start() {
    let pool = pool().await;
    insert(&pool, &gateway()).await.unwrap();
    stop_unfinished(&pool).await.unwrap();
    assert_eq!(find(&pool, "7d1c").await.unwrap().status, GatewayStatus::Ready);
    set_status(&pool, "7d1c", GatewayStatus::Installing, None).await.unwrap();
    stop_unfinished(&pool).await.unwrap();
    let found = find(&pool, "7d1c").await.unwrap();
    assert!(found.status == GatewayStatus::Failed && found.message.unwrap().contains("closed"));
}

#[tokio::test]
async fn devices_go_with_their_gateway() {
    let pool = pool().await;
    insert(&pool, &gateway()).await.unwrap();
    insert_device(&pool, &device()).await.unwrap();
    assert!(insert_device(&pool, &Device { id: "d2".into(), ..device() }).await.is_err(), "one address, one device");
    set_device_removing(&pool, "d1").await.unwrap();
    assert_eq!(devices_to_remove(&pool).await.unwrap().len(), 1);
    delete(&pool, "7d1c").await.unwrap();
    assert!(devices(&pool, "7d1c").await.unwrap().is_empty());
}
