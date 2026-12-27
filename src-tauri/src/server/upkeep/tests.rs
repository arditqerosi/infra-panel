use super::*;

#[test]
fn knows_which_containers_come_back() {
    let text = "yes\n/web\talways\trunning\n/db\tunless-stopped\trunning\n/job\ton-failure\trunning\n/tool\tno\trunning\n/old\talways\texited\n/off\tunless-stopped\texited\n/new\talways\tcreated\nshop_api\tswarm\trunning\nshop_api\tswarm\trunning\nshop_api\tswarm\texited\n";
    let docker = read_docker(text).unwrap();
    let of = |back: bool| docker.running.iter().filter(|c| c.comes_back == back).map(|c| c.name.as_str()).collect::<Vec<_>>();
    assert_eq!(of(true), ["db", "shop_api", "web"]);
    assert_eq!(of(false), ["job", "tool"]);
    assert_eq!(docker.starts, ["old"]);
    assert_eq!(docker.at_boot, AtBoot::Yes);
    assert_eq!(read_docker("\n"), None);
    assert_eq!(read_docker("unknown\n").unwrap().running, []);
}

#[tokio::test]
async fn a_deploy_or_a_backup_is_in_the_way() {
    let pool = crate::live_tests::pool().await;
    for sql in [
        "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', ''), ('t', 't', 'h', 'u', '')",
        "INSERT INTO projects (id, server_id, name, deploy_path, backup_copy_to, created_at) VALUES ('upkeep-p', 's', 'shop', '/srv', 't', '')",
        "INSERT INTO deployments (id, project_id, status, started_at) VALUES ('1', 'upkeep-p', 'success', '')",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    assert_eq!(in_the_way(&pool, "s").await.unwrap(), None);
    {
        let _busy = backup::Busy::start("upkeep-p").unwrap();
        assert!(in_the_way(&pool, "s").await.unwrap().unwrap().contains("backup"));
        // Its backups are copied there.
        assert!(in_the_way(&pool, "t").await.unwrap().is_some());
    }
    sqlx::query("UPDATE deployments SET status = 'running'").execute(&pool).await.unwrap();
    assert!(in_the_way(&pool, "s").await.unwrap().unwrap().contains("deploy of shop"));
    assert_eq!(in_the_way(&pool, "t").await.unwrap(), None);
}
