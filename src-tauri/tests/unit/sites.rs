use super::*;

#[test]
fn a_page_behind_a_sign_in_is_up() {
    assert!([200, 204, 301, 401, 403, 429].into_iter().all(is_up));
    assert!(![404, 410, 500, 502, 503].into_iter().any(is_up));
}

#[tokio::test]
async fn counts_how_often_a_site_answered() {
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO watched_sites (id, host, port, path) VALUES ('w', 'example.com', 8443, '/health')").execute(&pool).await.unwrap();
    let now = 1_800_000_000;
    assert_eq!(states(&pool, now).await.unwrap()[0].up_day, None);
    for (at, up, ms) in [(now - 60, true, Some(100)), (now - 120, false, None), (now - 2 * DAY, false, None), (now - 3 * DAY, false, None)] {
        sqlx::query("INSERT INTO site_checks (site_id, at, up, ms) VALUES ('w', ?, ?, ?)").bind(at).bind(up).bind(ms).execute(&pool).await.unwrap();
    }
    let state = states(&pool, now).await.unwrap().remove(0);
    assert_eq!(state.address, "example.com:8443/health");
    assert_eq!((state.up_day, state.up_month), (Some(50.0), Some(25.0)));
    assert!(state.last.unwrap().up);
    assert_eq!(state.speed.points.iter().map(|p| p.1).collect::<Vec<_>>(), vec![0.1]);
}

#[tokio::test]
async fn a_private_domain_is_out_of_reach_until_this_computer_is_on_the_vpn() {
    use crate::vpn::domain::{repository as domains, tests::domain, Domain};
    let pool = crate::live_tests::pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, created_at) VALUES ('s1', 'web-01', 'b', 22, 'u', 'x')").execute(&pool).await.unwrap();
    crate::vpn::repository::insert(&pool, &crate::vpn::model::tests::gateway()).await.unwrap();
    domains::insert(&pool, &Domain { was_private: true, ..domain() }).await.unwrap();
    domains::insert(&pool, &Domain { id: "v2".into(), domain: "new.example.com".into(), ..domain() }).await.unwrap();
    sqlx::query("INSERT INTO watched_sites (id, host, port, path) VALUES ('a', 'new.example.com', 443, '/'), ('b', 'staging.example.com', 443, '/')").execute(&pool).await.unwrap();
    let found: Vec<bool> = states(&pool, 0).await.unwrap().iter().map(|site| site.out_of_reach).collect();
    assert_eq!(found, [false, true]);
    domains::set_told(&pool, "v1").await.unwrap();
    assert!(!states(&pool, 0).await.unwrap()[1].out_of_reach, "it is public again, so an outage counts");
}
