use super::*;

#[test]
fn a_file_on_the_server_is_named_and_not_checked() {
    let lent = RemoteKubectl::File("/etc/my k3s.yaml".into()).wrap("cd '/srv' && ./deploy.sh").unwrap();
    assert_eq!(lent.command, "export KUBECONFIG='/etc/my k3s.yaml'; cd '/srv' && ./deploy.sh");
    assert!(lent.input.is_empty());
}

#[test]
fn a_terminal_says_when_it_cannot_read_the_file() {
    let command = terminal_with_file(Some("'/srv/app'"), "/etc/k3s.yaml");
    assert!(command.starts_with("[ -r '/etc/k3s.yaml' ] || echo "), "{command}");
    assert!(command.ends_with("export KUBECONFIG='/etc/k3s.yaml'; cd '/srv/app' && exec \"${SHELL:-sh}\" -l"), "{command}");
}

#[cfg(unix)]
mod in_a_shell {
    use super::*;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Output, Stdio};

    const SECRET: &str = "apiVersion: v1\ntoken: s3cr't $HOME \"x\"\n";

    fn folder() -> PathBuf {
        let path = std::env::temp_dir().join(format!("remote-kubectl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        path
    }

    fn start(folder: &Path, command: &str, input: &[u8]) -> Child {
        // With `exec` the child is the command itself. Without it, the `sh` of Linux stays around it
        // and would be the one that gets the signals.
        let mut child = Command::new("sh")
            .args(["-c", &format!("exec {command}")])
            .env("TMPDIR", folder)
            .env("SHELL", "/bin/sh")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child
    }

    fn run(folder: &Path, command: &str) -> Output {
        let lent = lend(command, SECRET.into());
        assert!(!lent.command.contains("s3cr"), "a secret on the command line");
        start(folder, &lent.command, &lent.input).wait_with_output().unwrap()
    }

    fn left(folder: &Path) -> usize {
        std::fs::read_dir(folder).unwrap().count()
    }

    #[test]
    fn a_command_gets_the_kubeconfig_and_nothing_stays() {
        let folder = folder();
        let output = run(&folder, "cat \"$KUBECONFIG\"; ls -l \"$KUBECONFIG\" | cut -c1-10; echo \"in=$(cat)\"");
        assert_eq!(String::from_utf8_lossy(&output.stdout), format!("{SECRET}-rw-------\nin=\n"));
        assert!(output.status.success());
        assert_eq!(left(&folder), 0);

        let failed = run(&folder, "echo why >&2; exit 7");
        assert_eq!((failed.status.code(), String::from_utf8_lossy(&failed.stderr).trim()), (Some(7), "why"));
        assert_eq!(left(&folder), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn half_a_kubeconfig_runs_nothing() {
        let folder = folder();
        let lent = lend("echo ran", SECRET.into());
        let output = start(&folder, &lent.command, &lent.input[..10]).wait_with_output().unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("did not arrive whole"));
        assert_eq!(left(&folder), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_stopped_command_cleans_up_and_a_killed_one_is_swept() {
        let folder = folder();
        let wait = |count| {
            for _ in 0..100 {
                if left(&folder) == count {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("{} files, expected {count}", left(&folder));
        };
        let signal = |child: &Child, name: &str| {
            assert!(Command::new("kill").args([name, &child.id().to_string()]).status().unwrap().success());
        };
        let lent = lend("sleep 1", SECRET.into());

        let mut stopped = start(&folder, &lent.command, &lent.input);
        wait(1);
        signal(&stopped, "-HUP");
        stopped.wait().unwrap();
        assert_eq!(left(&folder), 0);

        let mut killed = start(&folder, &lent.command, &lent.input);
        wait(1);
        signal(&killed, "-KILL");
        killed.wait().unwrap();
        assert_eq!(left(&folder), 1);
        // The next command removes it, and leaves the file of one that still runs.
        let mut running = start(&folder, &lent.command, &lent.input);
        wait(1);
        let output = run(&folder, "ls \"$(dirname \"$KUBECONFIG\")\" | wc -l");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "2");
        running.wait().unwrap();
        assert_eq!(left(&folder), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
