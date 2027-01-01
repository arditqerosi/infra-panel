use super::*;

pub(crate) fn server(name: &str, user: &str) -> Server {
    Server {
        id: format!("id-{name}"),
        name: name.into(),
        host: "127.0.0.1".into(),
        port: 22,
        username: user.into(),
        auth_type: "key".into(),
        ssh_key_encrypted: None,
        password_encrypted: None,
        monitored: false,
        jump_server_id: None,
        created_at: String::new(),
    }
}

fn is_valid_shell(script: &str) {
    use std::io::Write;
    let mut shell = std::process::Command::new("sh").arg("-n").stdin(std::process::Stdio::piped()).spawn().unwrap();
    shell.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert!(shell.wait().unwrap().success());
}

#[test]
fn the_scripts_are_valid_shell() {
    for (role, user) in [(Role::Control, "o'bob"), (Role::Worker, "root")] {
        let machine = Machine::new(server("a", user), role, [10, 0, 0, 1].into());
        let script = prepare_script(&machine, "id-1", "token: \"t\"\n", "table\n");
        is_valid_shell(&script);
        assert_eq!(script.contains("usermod"), role == Role::Control);
        assert!(script.contains(if role == Role::Control { "install.sh server" } else { "install.sh agent" }));
        assert!(script.contains("download/v1.36.8%2Bk3s1/$file"));
    }
    is_valid_shell(UNINSTALL);
}

#[test]
fn reads_nodes_and_members() {
    let nodes = read_nodes(
        r#"{"apiVersion":"v1","kind":"List","metadata":{},"items":[{"apiVersion":"v1","kind":"Node","metadata":{"name":"a"},"status":{"addresses":[{"type":"Hostname","address":"a"},{"type":"InternalIP","address":"10.0.0.1"}],"conditions":[{"type":"Ready","status":"Unknown"}]}}]}"#,
    )
    .unwrap();
    assert_eq!(nodes, [Node { name: "a".into(), address: "10.0.0.1".into(), ready: false }]);
    let members = read_members(r#"{"members":[{"ID":"1","peerURLs":["https://10.0.0.1:2380"]},{"ID":"2","peerURLs":["https://10.0.0.11:2380"],"isLearner":true}]}"#).unwrap();
    assert!(members[0].is_at([10, 0, 0, 1].into()) && !members[1].is_at([10, 0, 0, 1].into()));
    assert!(members[1].learner && !members[0].learner);
    assert!(read_nodes("nonsense").is_err());
}

#[cfg(unix)]
#[test]
fn a_command_tells_its_errors_only_when_it_fails() {
    let run = |command: &str| {
        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg(errors_last(command))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"input").unwrap();
        let output = child.wait_with_output().unwrap();
        (output.status.code().unwrap(), String::from_utf8(output.stdout).unwrap())
    };
    assert_eq!(run("sh -c 'cat; echo warning >&2'"), (0, "input".to_string()));
    let (code, text) = run("sh -c 'cat >/dev/null; echo Waiting for x; echo reason >&2; exit 4'");
    assert_eq!((code, without_progress(&text).as_str()), (4, "reason"));
}
