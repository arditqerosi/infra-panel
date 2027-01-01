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

/// The keys are not read here: that would be the real keychain.
#[tokio::test]
async fn a_vpn_gateway_arrives_with_its_devices_and_domains_but_never_without_its_key() {
    use crate::vpn::model::tests::{device, gateway};
    let old = crate::live_tests::pool().await;
    let server = "INSERT INTO servers (id, name, host, port, username, created_at) VALUES ('s1', 'web-01', 'b', 22, 'u', 'x')";
    sqlx::query(server).execute(&old).await.unwrap();
    assert_eq!(collect(&old, false).await.unwrap().version, VERSION_WITHOUT_VPN, "an older app may read it");
    vpn::insert(&old, &gateway()).await.unwrap();
    vpn::insert_device(&old, &device()).await.unwrap();
    let before = vpn_domains::dns::Before { provider_id: "p".into(), zone: "example.com".into(), records: vec![] };
    let domain = vpn_domains::Domain { was_private: true, fine_ports: vec![25], dns_before: Some(before), ..vpn_domains::tests::domain() };
    vpn_domains::repository::insert(&old, &domain).await.unwrap();

    let file = lock(&collect(&old, false).await.unwrap(), "a long passphrase".into()).unwrap();
    let contents: Contents = unlock(&file, "a long passphrase".into()).unwrap();
    assert_eq!(contents.version, VERSION);
    let new = crate::live_tests::pool().await;
    let result = add(&new, contents).await.unwrap();
    assert!(result.errors.len() == 1 && result.errors[0].contains("signing key"), "{result:?}");
    assert!(vpn::list(&new).await.unwrap().is_empty());

    let mut contents: Contents = unlock(&file, "a long passphrase".into()).unwrap();
    contents.vpn_gateways[0].row.domains[0].project_id = Some("not here".into());
    let mut import = Import { pool: &new, result: Imported::default() };
    import.vpn_rows(contents.vpn_gateways.remove(0).row).await.unwrap();
    assert_eq!(vpn::list(&new).await.unwrap(), [gateway()]);
    assert_eq!(vpn::devices(&new, &gateway().id).await.unwrap(), [device()]);
    let found = vpn_domains::repository::list(&new).await.unwrap().remove(0);
    assert_eq!((found.was_private, found.fine_ports, found.dns_before, found.project_id, found.state), (true, vec![25], domain.dns_before.clone(), None, None));

    let twice = VpnGateway { gateway: Gateway { id: "g2".into(), server_id: "s2".into(), ..gateway() }, ca_cert: "CA".into(), devices: vec![], domains: vec![vpn_domains::Domain { id: "v9".into(), gateway_id: "g2".into(), ..domain }] };
    sqlx::query(&server.replace("'s1'", "'s2'")).execute(&new).await.unwrap();
    import.vpn_rows(twice).await.unwrap();
    assert!(vpn::list(&new).await.unwrap().len() == 2 && import.result.errors[0].contains("already"), "the gateway counts more than one domain");
    vpn::set_status(&old, &gateway().id, GatewayStatus::Removing, None).await.unwrap();
    assert!(collect(&old, false).await.is_err_and(|e| e.contains("being installed or removed")));
}

/// Made with age 0.11.3 and an invented passphrase: an update must not lock people out of their files.
#[test]
fn a_file_of_an_older_version_still_opens() {
    use base64::Engine;
    let file = base64::engine::general_purpose::STANDARD
        .decode(concat!(
            "YWdlLWVuY3J5cHRpb24ub3JnL3YxCi0+IHNjcnlwdCBoVm1CT0lrNDJMSERkSnBMWHBRYXd3IDEwCk5rS3pPWE9PVHNSUll0WW4w",
            "aWNnZjBpL3M5eFdLajkrNTh3T1JGRlYyOVUKLS0tIGdsdHpsbUYwWVdBS09EVCtzN2ZKZGIvOHN0WDBpbk5VcGZha0Y4QVU2UkEK",
            "vrNBugRtgWkeSSiDCLuqSNxqhKujJeNXcd0lwhFdUcmPno518PmsMwjfgdB13v58Q+U4rQUodTYTdPYERal1yRllD2OC6bpn7808",
        ))
        .unwrap();
    let contents: Contents = unlock(&file, "an invented passphrase".into()).unwrap();
    assert_eq!((contents.version, contents.sites), (3, vec![("old.example".to_string(), 443)]));
}
