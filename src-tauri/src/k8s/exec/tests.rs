use super::*;

fn status(status: &str, reason: &str, message: &str) -> Status {
    Status {
        status: Some(status.into()),
        reason: Some(reason.into()),
        message: Some(message.into()),
        ..Default::default()
    }
}

#[test]
fn only_a_shell_that_could_not_run_is_explained() {
    assert_eq!(failure(&status("Success", "", "")), None);
    assert_eq!(failure(&status("Failure", "NonZeroExitCode", "command terminated with exit code 130")), None);
    let missing = r#"exec: "sh": executable file not found in $PATH"#;
    assert!(failure(&status("Failure", "InternalError", missing)).unwrap().contains("has no shell"));
    assert!(failure(&status("Failure", "InternalError", "container not running")).unwrap().contains("container not running"));
}
