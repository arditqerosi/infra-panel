use super::*;

#[tokio::test]
async fn local_commands_run_and_report_failure() {
    let ok = Executor::Local.run("printf hello; printf oops >&2").await.unwrap();
    assert!(ok.ok);
    assert_eq!((ok.stdout.as_str(), ok.stderr.as_str()), ("hello", "oops"));
    assert!(!Executor::Local.run("exit 3").await.unwrap().ok);
}

#[tokio::test]
async fn local_streams_keep_both_outputs_and_the_exit_status() {
    let mut seen = String::new();
    let result = Executor::Local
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
    }));
    assert_eq!(ssh.path("~/platform"), "\"$HOME\"/'platform'");
    assert_eq!(ssh.path("/srv/my app"), "'/srv/my app'");
    assert_eq!(ssh.describe(), "deploy@h");
}
