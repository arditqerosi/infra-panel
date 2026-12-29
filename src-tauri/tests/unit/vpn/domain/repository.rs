use super::*;
use crate::vpn::domain::cluster::Way;
use crate::vpn::domain::InCluster;
use crate::vpn::domain::tests::domain;
use crate::vpn::model::tests::gateway;
use crate::vpn::probe::decide;
use crate::vpn::repository as gateways;

#[tokio::test]
async fn a_domain_keeps_that_it_was_private_and_goes_with_its_gateway() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s1', 'web-01', 'h', 'u', '')").execute(&pool).await.unwrap();
    gateways::insert(&pool, &gateway()).await.unwrap();
    insert(&pool, &domain()).await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    set_found(&pool, "v1", &[3000], &[9000], &domain().addresses, &["/api".into()]).await.unwrap();
    set_paths(&pool, "v1", &domain().paths).await.unwrap();
    set_fine_ports(&pool, "v1", &[25]).await.unwrap();
    assert_eq!(list(&pool).await.unwrap(), [Domain { found_paths: vec!["/api".into()], unsure: vec![9000], fine_ports: vec![25], looked: true, ..domain() }]);
    assert!(insert(&pool, &Domain { id: "v2".into(), ..domain() }).await.unwrap_err().contains("already"));

    let way = Way { target: "10.0.0.5".parse().unwrap(), allow: "10.0.0.9/32".into() };
    let place = Some(InCluster { cluster_id: "c1".into(), namespace: "web".into(), ingress: "blog".into(), way });
    insert(&pool, &Domain { id: "v3".into(), domain: "b.example.com".into(), in_cluster: place.clone(), ..domain() }).await.unwrap();
    assert_eq!(find(&pool, "v3").await.unwrap().in_cluster, place);

    let before = Before { provider_id: "p1".into(), zone: "example.com".into(), records: vec![] };
    keep_dns(&pool, "v1", &before).await.unwrap();
    assert!(keep_dns(&pool, "v1", &Before { zone: "other".into(), ..before.clone() }).await.is_err());
    assert_eq!(find(&pool, "v1").await.unwrap().dns_before, Some(before));
    drop_kept_dns(&pool, "v1").await.unwrap();
    assert_eq!(find(&pool, "v1").await.unwrap().dns_before, None);

    let tested = Tested { finding: decide(vec![], None), leads_to: vec!["10.8.0.1".into()], leads_to_vpn: true, doubt: None, rule_is_live: true };
    for (state, was_private) in [(Verdict::Public, false), (Verdict::VpnOnly, true), (Verdict::Public, true)] {
        set_tested(&pool, "v1", state, "because", Some(&tested), "now").await.unwrap();
        let found = find(&pool, "v1").await.unwrap();
        assert_eq!((found.state, found.was_private, found.result.as_ref()), (Some(state), was_private, Some(&tested)));
    }
    set_told(&pool, "v1").await.unwrap();
    for (state, told) in [(Verdict::Unknown, true), (Verdict::VpnOnly, false)] {
        set_tested(&pool, "v1", state, "because", None, "now").await.unwrap();
        let found = find(&pool, "v1").await.unwrap();
        assert_eq!((found.told, found.result), (told, None));
    }
    gateways::delete(&pool, "7d1c").await.unwrap();
    assert!(list(&pool).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_domain_is_due_after_a_deploy_of_its_project_or_cluster() {
    let pool = crate::live_tests::pool().await;
    for statement in [
        "INSERT INTO servers (id, name, host, port, username, created_at) VALUES ('s1', 'web-01', 'b', 22, 'u', 'x')",
        "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's1', 'shop', '/srv', 'x')",
        "INSERT INTO clusters (id, name, access_kind, part_of, created_at) VALUES ('c', 'prod', 'kubeconfig', NULL, 'x'), ('c2', 'shop', 'kubeconfig', 'c', 'x')",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    crate::vpn::repository::insert(&pool, &crate::vpn::model::tests::gateway()).await.unwrap();
    let way = crate::vpn::domain::cluster::Way { target: "10.0.0.5".parse().unwrap(), allow: "10.0.0.9/32".into() };
    let place = crate::vpn::domain::InCluster { cluster_id: "c".into(), namespace: "web".into(), ingress: "web".into(), way };
    insert(&pool, &Domain { project_id: Some("p".into()), ..domain() }).await.unwrap();
    insert(&pool, &Domain { id: "v2".into(), domain: "x.example.com".into(), in_cluster: Some(place), ..domain() }).await.unwrap();
    let names = || async { due(&pool, "2026-12-29T09:50:00+00:00").await.unwrap().into_iter().map(|one| one.id).collect::<Vec<_>>() };
    assert_eq!(names().await, ["v1", "v2"], "never tested");
    for id in ["v1", "v2"] {
        set_tested(&pool, id, Verdict::VpnOnly, "", None, "2026-12-29T10:00:00+00:00").await.unwrap();
    }
    assert!(names().await.is_empty());
    sqlx::query("INSERT INTO deployments (id, project_id, status, started_at, finished_at) VALUES ('d', 'p', 'success', 'x', '2026-12-29T10:01:00+00:00')").execute(&pool).await.unwrap();
    assert_eq!(names().await, ["v1"]);
    sqlx::query("INSERT INTO pipeline_runs (id, cluster_id, version, kind, status, started_at, finished_at) VALUES ('r', 'c2', 'v', 'deploy', 'success', 'x', '2026-12-29T10:01:00+00:00')").execute(&pool).await.unwrap();
    assert_eq!(names().await, ["v1", "v2"], "a project of the same cluster was deployed");
}
