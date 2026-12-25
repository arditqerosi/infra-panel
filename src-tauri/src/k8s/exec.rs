use crate::events::Emitter;
use crate::runtime::shell::{ShellHandle, ShellInput};
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Status;
use kube::api::{AttachParams, TerminalSize};
use kube::{Api, Client};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// bash when the image has it, sh otherwise.
const SHELL: &str = "command -v bash >/dev/null 2>&1 && exec bash || exec sh";

/// Why the shell could not run. None when it ran and ended, whatever its exit code.
fn failure(status: &Status) -> Option<String> {
    if status.status.as_deref() != Some("Failure") || status.reason.as_deref() == Some("NonZeroExitCode") {
        return None;
    }
    let message = status.message.as_deref().unwrap_or("the cluster gave no reason");
    if message.contains("executable file not found") || message.contains("no such file or directory") {
        return Some("This container has no shell (its image does not include sh), so none can be opened in it.".into());
    }
    Some(format!("Could not open a shell: {message}"))
}

pub async fn start(
    client: Client,
    namespace: &str,
    pod: &str,
    container: Option<String>,
    cols: u16,
    rows: u16,
    emitter: Emitter,
    session_id: String,
) -> Result<ShellHandle, String> {
    let mut params = AttachParams::interactive_tty();
    if let Some(container) = container {
        params = params.container(container);
    }
    let mut process = Api::<Pod>::namespaced(client, namespace)
        .exec(pod, vec!["sh", "-c", SHELL], &params)
        .await
        .map_err(|e| format!("Could not open a shell in {pod}: {e}"))?;

    let mut stdin = process.stdin().ok_or("The shell has no input")?;
    let mut stdout = process.stdout().ok_or("The shell has no output")?;
    let mut size = process.terminal_size();
    let status = process.take_status();
    if let Some(size) = size.as_mut() {
        let _ = futures::SinkExt::send(size, TerminalSize { width: cols, height: rows }).await;
    }

    let cancel = CancellationToken::new();
    let (input, mut inputs) = mpsc::channel::<ShellInput>(64);

    let output_event = format!("pty-output-{session_id}");
    let exit_event = format!("pty-exit-{session_id}");
    let reader_cancel = cancel.clone();
    tokio::spawn(async move {
        let mut buf = [0u8; 8192];
        loop {
            let read = tokio::select! {
                _ = reader_cancel.cancelled() => break,
                read = stdout.read(&mut buf) => read,
            };
            match read {
                Ok(0) | Err(_) => break,
                Ok(n) => emitter.emit_json(&output_event, serde_json::json!(&buf[..n])),
            }
        }
        // A missing shell is only reported here: the exec itself is accepted first.
        if let (Some(status), false) = (status, reader_cancel.is_cancelled()) {
            if let Ok(Some(status)) = tokio::time::timeout(Duration::from_secs(2), status).await {
                if let Some(reason) = failure(&status) {
                    emitter.emit_json(&output_event, serde_json::json!(format!("\r\n{reason}").as_bytes()));
                }
            }
        }
        emitter.emit_json(&exit_event, serde_json::Value::Null);
        reader_cancel.cancel();
    });

    let writer_cancel = cancel.clone();
    tokio::spawn(async move {
        // Owns the process: dropping it closes the connection to the pod.
        let _process = process;
        loop {
            let input = tokio::select! {
                _ = writer_cancel.cancelled() => break,
                input = inputs.recv() => input,
            };
            match input {
                Some(ShellInput::Data(data)) => {
                    if stdin.write_all(&data).await.is_err() || stdin.flush().await.is_err() {
                        break;
                    }
                }
                Some(ShellInput::Resize(cols, rows)) => {
                    if let Some(size) = size.as_mut() {
                        let _ = futures::SinkExt::send(size, TerminalSize { width: cols, height: rows }).await;
                    }
                }
                None => break,
            }
        }
        writer_cancel.cancel();
    });

    Ok(ShellHandle { input, cancel })
}

#[cfg(test)]
mod tests {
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
}
