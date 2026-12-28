use super::*;

#[tokio::test]
async fn local_commands_run_and_report_failure() {
    let ok = Executor::Local(Default::default()).run("printf hello; printf oops >&2").await.unwrap();
    assert!(ok.ok);
    assert_eq!((ok.stdout.as_str(), ok.stderr.as_str()), ("hello", "oops"));
    assert!(!Executor::Local(Default::default()).run("exit 3").await.unwrap().ok);
}

#[tokio::test]
async fn local_streams_keep_both_outputs_and_the_exit_status() {
    let mut seen = String::new();
    let result = Executor::Local(Default::default())
        .stream("echo one; echo two >&2; exit 7", |chunk| seen.push_str(&chunk))
        .await;
    assert_eq!(seen, "one\ntwo\n");
    assert_eq!(result.unwrap_err(), "Command exited with status 7");
}

#[test]
fn remote_paths_keep_home_expandable() {
    let ssh = Executor::Ssh(Box::new(Server {
        id: "s".into(),
        name: "s".into(),
        host: "h".into(),
        port: 22,
        username: "deploy".into(),
        auth_type: "key".into(),
        ssh_key_encrypted: None,
        password_encrypted: None,
        monitored: false,
        jump_server_id: None,
        created_at: String::new(),
    }), None);
    assert_eq!(ssh.path("~/platform"), "\"$HOME\"/'platform'");
    assert_eq!(ssh.path("/srv/my app"), "'/srv/my app'");
    assert_eq!(ssh.describe(), "deploy@h");
}

fn local_cluster(kubeconfig: &str, context: Option<&str>) -> Cluster {
    Cluster {
        id: "c".into(),
        name: "c".into(),
        access_kind: "kubeconfig".into(),
        kubeconfig_path: Some(kubeconfig.into()),
        context: context.map(Into::into),
        server_id: None,
        remote_kubeconfig_path: None,
        environment: "local".into(),
        read_only: false,
        repo_path: None,
        profile_path: "infra/panel.yaml".into(),
        namespaces: None,
        monitored: false,
        created_at: String::new(),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn local_commands_get_the_clusters_context_and_not_the_current_one() {
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    let cluster = local_cluster("/tmp/some kubeconfig", Some("k3d-chosen"));
    let executor = Executor::for_cluster(&pool, &cluster).await.unwrap();

    let files = executor.run("printf %s \"$KUBECONFIG\"").await.unwrap().stdout;
    let (overlay, base) = files.split_once(':').unwrap();
    assert_eq!(base, "/tmp/some kubeconfig");
    assert!(std::fs::read_to_string(overlay).unwrap().contains("current-context: \"k3d-chosen\""));

    let mut streamed = String::new();
    executor.stream("printf %s \"$KUBECONFIG\"", |chunk| streamed.push_str(&chunk)).await.unwrap();
    assert_eq!(streamed, files);

    // A step that sets its own still wins.
    let own = executor.run("export KUBECONFIG=/own; printf %s \"$KUBECONFIG\"").await.unwrap().stdout;
    assert_eq!(own, "/own");

    drop(executor);
    assert!(!std::path::Path::new(overlay).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_cluster_without_a_context_still_uses_its_own_kubeconfig() {
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    let executor = Executor::for_cluster(&pool, &local_cluster("/tmp/other", None)).await.unwrap();
    assert_eq!(executor.run("printf %s \"$KUBECONFIG\"").await.unwrap().stdout, "/tmp/other");
}

#[test]
fn remote_commands_get_the_clusters_kubeconfig() {
    assert_eq!(remote_shell("cd '/srv' && ./deploy.sh", None), "cd '/srv' && ./deploy.sh");
    assert_eq!(
        remote_shell("cd '/srv' && ./deploy.sh", Some("/etc/my k3s.yaml")),
        "export KUBECONFIG='/etc/my k3s.yaml'; cd '/srv' && ./deploy.sh"
    );
}
