use super::*;

#[test]
fn an_address_tells_the_repository_without_its_secrets() {
    let same = "github.com/me/shop";
    for origin in ["https://github.com/me/shop.git", "git@github.com:me/shop.git", "https://me:secret@GitHub.com/me/shop/", "ssh://git@github.com/me/shop"] {
        assert_eq!(repository_of(origin), same, "{origin}");
    }
}

#[test]
fn a_server_is_ready_when_it_has_the_repository_and_its_files() {
    let found = |origin: &str, files: &str| read_folder(&format!("found\n{origin}\n{files}"));
    let levels = |new: &Folder, old| compare("~/shop", "two", "one", new, old).into_iter().map(|f| f.level).collect::<Vec<_>>();
    let one = || Ok(found("https://x/shop", ".env\nnode_modules/"));
    assert_eq!(levels(&read_folder("no-folder"), one()), [Level::Bad]);
    assert_eq!(levels(&read_folder("no-git"), one()), [Level::Bad]);
    assert_eq!(levels(&found("https://x/other", ".env"), one()), [Level::Bad]);
    assert_eq!(levels(&found("https://x/shop", ".env\nnode_modules/\nown"), one()), [Level::Fine, Level::Fine]);
    let missing = compare("~/shop", "two", "one", &found("https://x/shop", "node_modules/"), one());
    assert_eq!((missing[1].level, missing[1].items.clone()), (Level::Warning, vec![".env".to_string()]));
    assert_eq!(levels(&found("https://x/shop", ".env"), Err("no answer".into())), [Level::Fine, Level::Unknown]);
}

#[tokio::test]
async fn the_other_control_servers_are_ways_in_and_then_what_was_added() {
    let pool = crate::live_tests::pool().await;
    for id in ["a", "b", "c", "d"] {
        sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, created_at) VALUES (?1, ?1, ?1, 22, 'root', 'key', '')").bind(id).execute(&pool).await.unwrap();
    }
    let mut cluster = Cluster {
        id: "x".into(),
        access_kind: ACCESS_SSH_TUNNEL.into(),
        server_id: Some("b".into()),
        remote_kubeconfig_path: Some(crate::cluster::setup::config::KUBECONFIG.into()),
        more_servers: Some("d, gone, b".into()),
        ..crate::live_tests::cluster()
    };
    let names = |found: Vec<Server>| found.into_iter().map(|s| s.id).collect::<Vec<_>>().join(" ");
    repository::save(&pool, &cluster).await.unwrap();
    assert_eq!(names(ways_in(&pool, &cluster).await.unwrap()), "b d");
    sqlx::query("INSERT INTO cluster_setups (id, name, environment, network, status, doing, log, created_at) VALUES ('x', 'x', 'local', 'private', 'done', '', '', '')").execute(&pool).await.unwrap();
    for (position, (id, role)) in [("a", "control"), ("c", "worker"), ("b", "control")].into_iter().enumerate() {
        sqlx::query("INSERT INTO cluster_nodes (cluster_id, server_id, position, name, role, address, state, detail, started, was_ready) VALUES ('x', ?1, ?2, ?1, ?3, '10.0.0.1', 'ready', '', 1, 1)")
            .bind(id)
            .bind(position as i64)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
    }
    assert_eq!(names(ways_in(&pool, &cluster).await.unwrap()), "b a d");

    assert!(change_over(&pool, cluster.clone(), "c").await.is_err(), "a worker is no way in");
    change_over(&pool, cluster.clone(), "d").await.unwrap();
    let changed = repository::find(&pool, "x").await.unwrap();
    assert_eq!(names(ways_in(&pool, &changed).await.unwrap()), "d a b", "the one before stays");

    cluster.remote_kubeconfig_path = Some("/own/file".into());
    assert_eq!(names(ways_in(&pool, &cluster).await.unwrap()), "b d");
}
