use super::*;

#[cfg(unix)]
mod in_a_shell {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    struct Place(PathBuf);

    /// A folder for temporary files, and a `helm` that says what it was given.
    fn place(helm: &str) -> Place {
        let path = std::env::temp_dir().join(format!("helm-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("tmp")).unwrap();
        std::fs::write(path.join("helm"), format!("#!/bin/sh\n{helm}")).unwrap();
        std::fs::set_permissions(path.join("helm"), std::fs::Permissions::from_mode(0o755)).unwrap();
        Place(path)
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn run(place: &Path, script: &str, input: &[u8]) -> Output {
        let command = format!("PATH={0}:$PATH TMPDIR={0}/tmp {1}", place.display(), sh(script));
        Executor::Local(Default::default()).run_with_input(&command, input).await.unwrap()
    }

    fn left(place: &Path) -> Vec<String> {
        let folder = std::fs::read_dir(place.join("tmp")).unwrap().next();
        let Some(folder) = folder else { return Vec::new() };
        let mut files: Vec<_> = std::fs::read_dir(folder.unwrap().path()).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        files
    }

    async fn ended(place: &Path, id: &str) -> String {
        for _ in 0..50 {
            let seen = run(place, &look_script(id), b"").await.stdout;
            if !seen.starts_with("running") {
                return seen;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("it did not end");
    }

    const SETTINGS: &str = "password: s3cr't $HOME\n";

    fn sent(run: &str) -> Vec<u8> {
        archive(&[("settings", SETTINGS.as_bytes()), ("run.sh", run.as_bytes()), ("kube", b"the kubeconfig"), ("chart.tgz", &[7; 3000]), ("whole", b"")]).unwrap()
    }

    #[tokio::test]
    async fn a_reading_command_gets_everything_and_leaves_nothing() {
        let place = place("echo \"$1|$2\"; cat; cat \"$KUBECONFIG\"; wc -c < chart.tgz; ls settings; exit 3");
        let output = run(&place.0, &read_script("a", None, &words(&["it's", "$HOME"])), &sent("")).await;
        assert!(output.stdout.starts_with(&format!("it's|$HOME\n{SETTINGS}the kubeconfig")), "{}", output.stdout);
        assert!(output.stdout.contains("3000") && !output.ok);
        assert!(left(&place.0).is_empty());
    }

    #[tokio::test]
    async fn a_change_goes_on_alone_and_its_result_is_found() {
        let place = place("ls; cat; sleep 0.5; echo \"done $1\"; exit \"$2\"");
        for (id, code) in [("good", "0"), ("bad", "4")] {
            let script = run_script(None, &words(&["install", code]));
            let started = run(&place.0, &start_script(id), &sent(&script)).await;
            assert_eq!(started.stdout.trim(), "started", "{}", started.stderr);
            let seen = ended(&place.0, id).await;
            let (state, log) = seen.split_once(SECTION).unwrap();
            assert_eq!(state.trim(), code);
            assert!(log.contains("done install") && log.contains("s3cr't $HOME"), "{log}");
            assert!(!log.lines().any(|line| line == "settings"), "the settings were on the disk while Helm ran");
            assert_eq!(left(&place.0), ["log", "pid", "run.sh", "status", "whole"]);
            std::fs::remove_dir_all(place.0.join(format!("tmp/deployment-helm.{id}"))).unwrap();
        }
    }

    #[tokio::test]
    async fn half_of_it_starts_nothing() {
        let place = place("touch \"$TMPDIR/../ran\"");
        let whole = sent(&run_script(None, &words(&["install"])));
        for cut in [whole.len() / 2, whole.len() - 1600, 0] {
            let output = run(&place.0, &start_script("a"), &whole[..cut]).await;
            assert!(!output.ok && output.stderr.contains("did not arrive whole"), "{cut}: {}", output.stderr);
        }
        assert!(left(&place.0).is_empty() && !place.0.join("ran").exists());
    }

    #[tokio::test]
    async fn a_killed_helm_is_not_taken_for_a_success() {
        let place = place("kill -9 \"$PPID\"; exit 0");
        run(&place.0, &start_script("a"), &sent(&run_script(None, &words(&["install"])))).await;
        assert!(ended(&place.0, "a").await.starts_with("cut"));
        assert_eq!(run(&place.0, &look_script("b"), b"").await.stdout.trim(), "gone");
    }
}

#[test]
fn a_log_does_not_show_a_password() {
    assert_eq!(readable("fine\npassword=s3cret\nIt is: hunter2!\n", &["hunter2".to_string()]), "fine\n(hidden)\nIt is: (hidden)!");
}
