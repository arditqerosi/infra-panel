use super::*;

/// Uses rows without keychain entries, so it never touches the real keychain.
#[tokio::test]
async fn everything_arrives_once_and_nothing_is_replaced() {
    let old = crate::live_tests::pool().await;
    for statement in [
        "INSERT INTO servers (id, name, host, port, username, monitored, created_at) VALUES ('s1', 'bastion', 'b', 22, 'u', 1, 'x')",
        "INSERT INTO servers (id, name, host, port, username, monitored, jump_server_id, created_at) VALUES ('s2', 'inner', '10.0.0.2', 2222, 'u', 0, 's1', 'x')",
        "INSERT INTO projects (id, server_id, name, deploy_path, auto_deploy, backup_schedule, backup_hour, backup_copy_to, deployed_by, only_when_ci_passed, created_at) VALUES ('p', 's2', 'shop', '/srv', 1, 'daily', 4, 's1', 'ci', 1, 'x')",
        "INSERT INTO clusters (id, name, access_kind, server_id, monitored, created_at) VALUES ('c', 'prod', 'ssh_tunnel', 's2', 1, 'x')",
        "INSERT INTO saved_commands (id, server_id, name, command, confirm) VALUES ('k', 's1', 'disk', 'df -h', 1)",
        "INSERT INTO git_accounts (id, provider, name, address, created_at) VALUES ('g', 'gitlab', 'ann', 'https://git.example.com', 'x')",
        "INSERT INTO watched_sites (id, host, port, path) VALUES ('w', 'example.com', 443, '/health')",
        "INSERT INTO server_limits (server_id, cpu, disk) VALUES ('s1', 70, 80)",
        "INSERT INTO cluster_limits (cluster_id, memory) VALUES ('c', 60)",
        "INSERT INTO cluster_backups (cluster_id, schedule, hour, copy_to, before_deploy, since) VALUES ('c', 'weekly', 4, 's1', 1, 'x')",
        "INSERT INTO cluster_states (cluster_id, schedule, hour, copy_to, since) VALUES ('c', NULL, 5, 's1', 'x')",
        "INSERT INTO cluster_setups (id, name, environment, network, status, created_at) VALUES ('c', 'prod', 'production', 'private', 'done', 'x'), ('d', 'half', 'local', 'private', 'stopped', 'x')",
        "INSERT INTO cluster_nodes (cluster_id, server_id, position, name, role, address, state, was_ready) VALUES ('c', 's2', 0, 'inner', 'control', '10.0.0.2', 'ready', 1), ('d', 's1', 0, 'bastion', 'control', '10.0.0.1', 'failed', 0)",
    ] {
        sqlx::query(statement).execute(&old).await.unwrap();
    }
    let file = lock(&collect(&old, false).await.unwrap(), "a long passphrase".into()).unwrap();
    assert!(!file.windows(7).any(|part| part == b"bastion"));
    assert!(unlock::<Contents>(&file, "another passphrase".into()).is_err_and(|e| e.contains("passphrase")));
    assert!(unlock::<Contents>(b"something else", "a long passphrase".into()).is_err_and(|e| e.contains("Not a file")));

    let new = crate::live_tests::pool().await;
    let result = add(&new, unlock(&file, "a long passphrase".into()).unwrap()).await.unwrap();
    assert_eq!(result, Imported { added: 7, skipped: 0, auto_deploy_off: vec!["shop".into()], errors: vec![] });
    assert_eq!(limits::of(&new, Owner::Cluster, "c").await, Limits { cpu: None, memory: Some(60.0), disk: None });
    let backups = crate::backup::cluster::settings(&new, "c").await.unwrap();
    assert_eq!((backups.schedule.as_deref(), backups.hour, backups.copy_to.as_deref(), backups.before_deploy), (Some("weekly"), 4, Some("s1"), true));
    assert_eq!(state::settings(&new, "c").await.unwrap(), state::Settings { schedule: None, hour: 5, copy_to: Some("s1".into()) });
    assert!(cluster_accounts("c").contains(&state::key_account("c")), "without its key a copy cannot be opened");
    assert!(all::<Cluster>(&new, "clusters").await.unwrap()[0].monitored);
    let nodes = setups::find(&new, "c").await.unwrap().unwrap().nodes;
    assert_eq!((nodes.len(), nodes[0].server_id.as_str(), nodes[0].was_ready), (1, "s2", true));
    assert!(setups::find(&new, "d").await.unwrap().is_none(), "a cluster that is not finished stays behind");
    assert_eq!(limits::of(&new, Owner::Server, "s1").await, Limits { cpu: Some(70.0), memory: None, disk: Some(80.0) });
    assert_eq!(sqlx::query_scalar::<_, String>("SELECT path FROM watched_sites").fetch_one(&new).await.unwrap(), "/health");
    assert_eq!(all::<GitAccount>(&new, "git_accounts").await.unwrap()[0].address, "https://git.example.com");
    let project = &all::<Project>(&new, "projects").await.unwrap()[0];
    assert!(!project.auto_deploy);
    assert_eq!((project.backup_schedule.as_deref(), project.backup_hour, project.backup_copy_to.as_deref()), (Some("daily"), 4, Some("s1")));
    assert_eq!((project.deployed_by.as_str(), project.only_when_ci_passed), ("ci", true));
    let mut old_file = serde_json::to_value(project).unwrap();
    for field in ["deployed_by", "only_when_ci_passed"] {
        old_file.as_object_mut().unwrap().remove(field);
    }
    let from_old: Project = serde_json::from_value(old_file).unwrap();
    assert_eq!((from_old.deployed_by.as_str(), from_old.only_when_ci_passed), ("app", false));
    let servers = all::<Server>(&new, "servers").await.unwrap();
    assert!(servers.iter().any(|s| s.jump_server_id.as_deref() == Some("s1") && !s.monitored && s.port == 2222));

    sqlx::query("UPDATE servers SET name = 'renamed here' WHERE id = 's1'").execute(&new).await.unwrap();
    let again = add(&new, unlock(&file, "a long passphrase".into()).unwrap()).await.unwrap();
    assert_eq!((again.added, again.skipped), (0, 7));
    assert!(all::<Server>(&new, "servers").await.unwrap().iter().any(|s| s.name == "renamed here"));

    let newer = Contents { version: VERSION + 1, ..Default::default() };
    assert!(add(&new, newer).await.is_err());
}

#[tokio::test]
async fn a_project_that_arrives_is_reached_like_the_cluster_that_is_here() {
    let here = crate::live_tests::pool().await;
    let owner = Cluster { id: "c".into(), context: Some("mine".into()), read_only: true, ..crate::live_tests::cluster() };
    clusters::save(&here, &owner).await.unwrap();
    let theirs = Cluster { context: Some("theirs".into()), read_only: false, ..owner.clone() };
    let shop = Cluster { id: "shop".into(), name: "shop".into(), namespaces: Some("shop".into()), ..theirs.clone() }.reached_like(&theirs);
    let item = |row: Cluster| Item { row, secrets: BTreeMap::new() };
    let file = Contents { version: VERSION, clusters: vec![item(shop), item(theirs)], ..Default::default() };

    let result = add(&here, file).await.unwrap();
    assert_eq!((result.added, result.skipped, result.errors.len()), (1, 1, 0));
    let shop = clusters::find(&here, "shop").await.unwrap();
    assert_eq!((shop.context.as_deref(), shop.read_only), (Some("mine"), true), "a cluster that is read-only here stays that for its projects");
}
