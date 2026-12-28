//! Runs scripts in the containers of a cluster.

use super::find::Target;
use crate::backup::engines::Kind;
use crate::ssh::shell_quote;
use k8s_openapi::api::core::v1::Pod;
use kube::api::AttachParams;
use kube::{Api, Client};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const LOOK: Duration = Duration::from_secs(60);

/// Only so that a connection that hangs does not block all later backups.
pub(super) const TRANSFER: Duration = Duration::from_secs(6 * 3600);

/// Runs a script in a container. `input` comes with its length: not every cluster tells the
/// program in the pod that its input is over.
pub(super) async fn exec<W: AsyncWrite + Unpin>(
    client: &Client,
    target: &Target,
    script: &str,
    input: Option<(u64, &mut (dyn AsyncRead + Unpin + Send))>,
    output: &mut W,
    limit: Duration,
) -> Result<(), String> {
    let script = shell_quote(script);
    // The password through stdin: a command is written to the audit log of the cluster.
    let with_password = target.database.kind == Kind::Redis;
    let read = if with_password { "IFS= read -r PANEL_PASSWORD; export PANEL_PASSWORD\n" } else { "" };
    let command = match &input {
        Some((length, _)) => format!("{read}head -c {length} | sh -c {script} sh \"$1\""),
        None => format!("{read}sh -c {script} sh \"$1\" </dev/null"),
    };
    let params = AttachParams::default()
        .container(&target.database.container)
        .stdin(with_password || input.is_some())
        .stdout(true)
        .stderr(true)
        .max_stdin_buf_size(256 * 1024)
        .max_stdout_buf_size(256 * 1024);
    let run = async {
        let pods = Api::<Pod>::namespaced(client.clone(), &target.namespace);
        let mut process = pods
            .exec(&target.pod, ["sh", "-c", &command, "sh", &target.database.name], &params)
            .await
            .map_err(|e| e.to_string())?;
        let stdin = process.stdin();
        let mut stdout = process.stdout().ok_or("No output stream")?;
        let stderr = process.stderr().ok_or("No error stream")?;
        let status = process.take_status().ok_or("No exit status")?;

        let send = async {
            if let Some(mut stdin) = stdin {
                // A program that stops early says why in stderr; that it no longer reads is no news.
                if with_password && stdin.write_all(format!("{}\n", target.password).as_bytes()).await.is_err() {
                    return Ok(());
                }
                if let Some((_, input)) = input {
                    let mut buffer = vec![0; 128 * 1024];
                    loop {
                        let count = input.read(&mut buffer).await.map_err(|e| e.to_string())?;
                        if count == 0 || stdin.write_all(&buffer[..count]).await.is_err() {
                            break;
                        }
                    }
                }
                let _ = stdin.flush().await;
                // Kept open until the program ends: closing it can end the whole connection.
                std::future::pending::<()>().await;
            }
            std::future::pending::<Result<(), String>>().await
        };
        let mut errors = Vec::new();
        let receive = async {
            let mut stderr = stderr.take(64 * 1024);
            let (copied, _) = tokio::join!(tokio::io::copy(&mut stdout, output), stderr.read_to_end(&mut errors));
            copied.map_err(|e| e.to_string())
        };
        tokio::select! {
            sent = send => sent?,
            received = receive => { received?; }
        }
        match status.await {
            Some(status) if status.status.as_deref() == Some("Success") => Ok(()),
            status => {
                let text = String::from_utf8_lossy(&errors);
                let text = text.trim();
                let start = text.char_indices().rev().nth(1500).map_or(0, |(index, _)| index);
                Err(match (text.is_empty(), status.and_then(|s| s.message)) {
                    (false, _) => text[start..].to_string(),
                    (true, Some(message)) => message,
                    (true, None) => "The connection to the pod ended early".to_string(),
                })
            }
        }
    };
    tokio::time::timeout(limit, run).await.map_err(|_| "The pod did not answer in time".to_string())?
}

pub(crate) async fn ask(client: &Client, target: &Target, script: &str) -> Result<String, String> {
    let mut output = Vec::new();
    exec(client, target, script, None, &mut output, LOOK).await?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}
