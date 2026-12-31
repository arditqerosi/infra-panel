use super::*;

#[tokio::test]
async fn on_this_computer_a_person_installs_it() {
    let here = Executor::Local(Default::default());
    assert_eq!(state(&here).await.unwrap().offered, None);
    assert!(install(&here).await.unwrap_err().contains("on servers only"));
}

#[cfg(unix)]
mod in_a_shell {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    struct Place(PathBuf);

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A server whose programs do what the test says. `tar` unpacks a file that says "new".
    fn place(processor: &str, curl: &str, checksum: &str) -> Place {
        let path = std::env::temp_dir().join(format!("helm-install-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("tmp")).unwrap();
        let uname = format!("[ \"$1\" = -s ] && echo Linux || echo {processor}");
        let tar = "mkdir -p \"$4/$(dirname \"$5\")\" && echo new > \"$4/$5\"";
        for (name, does) in [("uname", uname.as_str()), ("curl", curl), ("sha256sum", checksum), ("tar", tar)] {
            std::fs::write(path.join(name), format!("#!/bin/sh\n{does}\n")).unwrap();
            std::fs::set_permissions(path.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Place(path)
    }

    impl Place {
        fn target(&self) -> PathBuf {
            self.0.join("bin/helm")
        }

        fn run(&self) -> Result<(), String> {
            let script = format!("root() {{ \"$@\"; }}\n{}", script(self.target().to_str().unwrap()));
            let path = format!("{}:/usr/bin:/bin", self.0.display());
            let output = std::process::Command::new("sh").args(["-c", &script]).env("PATH", path).env("TMPDIR", self.0.join("tmp")).output().unwrap();
            assert_eq!(std::fs::read_dir(self.0.join("tmp")).unwrap().count(), 0, "the download stayed");
            output.status.success().then_some(()).ok_or_else(|| String::from_utf8(output.stderr).unwrap())
        }
    }

    #[test]
    fn it_takes_the_file_and_checksum_of_the_processor() {
        for (processor, system, sum) in [("x86_64", "linux-amd64", AMD64), ("aarch64", "linux-arm64", ARM64)] {
            let place = place(processor, "echo \"$@\" > \"$(dirname \"$0\")/asked\"", "cat > \"$(dirname \"$0\")/checked\"");
            place.run().unwrap();
            assert_eq!(std::fs::read_to_string(place.target()).unwrap(), "new\n");
            assert_eq!(std::fs::metadata(place.target()).unwrap().permissions().mode() & 0o777, 0o755);
            assert!(std::fs::read_to_string(place.0.join("asked")).unwrap().contains(&format!("https://get.helm.sh/helm-v{VERSION}-{system}.tar.gz")));
            assert!(std::fs::read_to_string(place.0.join("checked")).unwrap().starts_with(sum));
        }
    }

    #[test]
    fn nothing_is_written_when_something_is_wrong() {
        for (processor, curl, checksum, says) in [
            ("x86_64", "exit 22", "exit 0", "could not be downloaded"),
            ("x86_64", "exit 0", "exit 1", "checksum"),
            ("riscv64", "exit 0", "exit 0", "processor"),
        ] {
            let place = place(processor, curl, checksum);
            assert!(place.run().unwrap_err().contains(says));
            assert!(!place.target().exists());
        }
    }

    #[test]
    fn a_helm_that_is_there_stays() {
        let place = place("x86_64", "exit 0", "exit 0");
        std::fs::create_dir_all(place.0.join("bin")).unwrap();
        std::fs::write(place.target(), "old").unwrap();
        assert!(place.run().unwrap_err().contains("already"));
        assert_eq!(std::fs::read_to_string(place.target()).unwrap(), "old");
    }
}
