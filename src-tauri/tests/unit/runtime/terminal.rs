use super::*;
#[cfg(unix)]
use crate::events::testing::Collector;
#[cfg(unix)]
use std::time::Duration;

#[test]
fn the_remote_shell_starts_in_the_repository() {
    assert_eq!(remote_command(None, None), "exec \"${SHELL:-sh}\" -l");
    assert_eq!(
        remote_command(Some("'/srv/app'".into()), Some("/etc/k3s.yaml")),
        "[ -r '/etc/k3s.yaml' ] && export KUBECONFIG='/etc/k3s.yaml'; cd '/srv/app' && exec \"${SHELL:-sh}\" -l"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_local_terminal_answers_and_cleans_up() {
    let overlay = crate::cluster::service::write_context_overlay(&uuid::Uuid::new_v4().to_string(), "k3d-test").unwrap();
    assert!(std::fs::read_to_string(&overlay).unwrap().contains("current-context: \"k3d-test\""));
    let collector = Arc::new(Collector::default());
    let handle = start_local(
        &std::env::temp_dir(),
        &[("PANEL_VALUE".into(), "forty-two".into())],
        Some(overlay.clone()),
        90,
        25,
        collector.clone(),
        "t".into(),
    )
    .unwrap();
    handle
        .input
        .send(ShellInput::Data(b"echo is-$PANEL_VALUE; exit\n".to_vec()))
        .await
        .unwrap();
    for _ in 0..200 {
        if !collector.named("pty-exit-t").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let output: Vec<u8> = collector
        .named("pty-output-t")
        .iter()
        .flat_map(|chunk| chunk.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect::<Vec<_>>())
        .collect();
    assert!(String::from_utf8_lossy(&output).contains("is-forty-two"));
    assert_eq!(collector.named("pty-exit-t").len(), 1);
    assert!(!overlay.exists());
}
