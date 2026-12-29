use super::*;

#[test]
fn a_lost_connection_is_no_success() {
    assert!(read_output("half of the answ").is_none());
    let output = read_output("text\n\n---end---3\n").unwrap();
    assert_eq!((output.text.as_str(), output.status.as_str()), ("text", "3"));
    assert_eq!(read_output("\n---end---0\n").unwrap().text, "");
}

/// Runs the wrapper itself, on this machine, with an `id` that says it is root.
#[cfg(unix)]
#[test]
fn a_failed_script_is_told_as_failed() {
    let folder = std::env::temp_dir().join(format!("wrapped-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("id"), "#!/bin/sh\necho 0\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder.join("id"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |script: &str| {
        let path = format!("{}:{}", folder.display(), std::env::var("PATH").unwrap());
        let output = std::process::Command::new("sh").arg("-c").arg(wrapped(script)).env("PATH", path).output().unwrap();
        read_output(&String::from_utf8(output.stdout).unwrap()).unwrap()
    };
    let failed = run("echo 'it is'; exit 3");
    let fine = run("true");
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!((failed.status.as_str(), failed.text.as_str()), ("3", "it is"));
    assert_eq!((fine.status.as_str(), fine.text.as_str()), ("0", ""));
}
