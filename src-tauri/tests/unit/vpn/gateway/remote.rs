#[cfg(unix)]
use super::*;
#[cfg(unix)]
use crate::vpn::model::tests::gateway;

#[cfg(unix)]
fn remote() -> Remote {
    Remote::new(
        Server {
            id: "s1".into(),
            name: "web-01".into(),
            host: "h".into(),
            port: 22,
            username: "root".into(),
            auth_type: "key".into(),
            ssh_key_encrypted: None,
            password_encrypted: None,
            monitored: true,
            jump_server_id: None,
            created_at: String::new(),
        },
        "7d1c",
    )
}

#[cfg(unix)]
#[test]
fn every_script_is_valid_and_looks_whose_gateway_it_is() {
    let remote = remote();
    let gateway = Gateway { routes: vec!["10.0.0.0/24".into()], ..gateway() };
    let signed = Signed { cert: "CERT\n".into(), key: "KEY\n".into(), ends: String::new() };
    for script in [
        remote.packages_script(),
        remote.settings_script(&gateway, &signed, "TLS\n").unwrap(),
        remote.firewall_script(&gateway).unwrap(),
        remote.start_script(&gateway),
        remote.remove_script(),
        remote.let_in_script(&crate::vpn::model::tests::device()).unwrap(),
        remote.shut_out_script("d1"),
        remote.state_script(),
    ] {
        assert!(script.contains("/owner") && script.contains("7d1c"));
        let output = std::process::Command::new("sh").args(["-n", "-c", &script]).output().unwrap();
        assert!(output.status.success(), "{}\n{script}", String::from_utf8_lossy(&output.stderr));
    }
}

/// Runs `sync` for real, with a firewall that is a file.
#[cfg(unix)]
#[test]
fn only_lines_that_the_app_added_are_taken_away() {
    let folder = std::env::temp_dir().join(format!("vpn-sync-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.display().to_string();
    // The port was open before the app came.
    std::fs::write(folder.join("rules"), "allow 1194/udp\n").unwrap();
    let run = |lines: &[&str]| {
        let lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
        let script = sync(
            "ufw",
            &lines,
            &format!(r#"grep -qxF -- "$line" {path}/rules"#),
            &format!(r#"{{ grep -qxF -- "$line" {path}/rules || printf '%s\n' "$line" >> {path}/rules; }}"#),
            &format!(r#"grep -vxF -- "$line" {path}/rules > {path}/left; mv {path}/left {path}/rules"#),
        )
        .replace(FOLDER, &path);
        let output = std::process::Command::new("sh").args(["-c", &format!("fail() {{ echo \"$1\"; exit 1; }}\n{script}")]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        (read("rules"), read("ufw"))
    };
    let first = run(&["allow 1194/udp", "allow 80"]);
    assert_eq!(first, ("allow 1194/udp\nallow 80\n".into(), "allow 80\n".into()));
    assert_eq!(run(&["allow 1194/udp", "allow 80"]), first, "a second run changes nothing");
    let changed = run(&["allow 1194/udp", "allow 80,5432"]);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(changed, ("allow 1194/udp\nallow 80,5432\n".into(), "allow 80,5432\n".into()));
}
