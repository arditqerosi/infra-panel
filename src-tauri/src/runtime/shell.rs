//! Interactive terminals into a pod or a container. Output goes to the window as
//! `pty-output-<session>` (the event the SSH terminal already uses), input comes back here.

use crate::events::Emitter;
use crate::ssh::{PtySession, SshSession};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};
use tokio_util::sync::CancellationToken;

pub enum ShellInput {
    Data(Vec<u8>),
    Resize(u16, u16),
}

pub struct ShellHandle {
    pub input: mpsc::Sender<ShellInput>,
    pub cancel: CancellationToken,
}

/// Carries a terminal that runs on a server to the window and back.
pub fn over_ssh(session: SshSession, mut pty: PtySession, emitter: Emitter, session_id: String) -> ShellHandle {
    let cancel = CancellationToken::new();
    let (input, mut inputs) = mpsc::channel::<ShellInput>(64);
    let task_cancel = cancel.clone();
    tokio::spawn(async move {
        // The SSH session must outlive the terminal that runs on it.
        let _session = session;
        let output_event = format!("pty-output-{session_id}");
        let mut buf = [0u8; 8192];
        'session: loop {
            if task_cancel.is_cancelled() {
                break;
            }
            while let Ok(input) = inputs.try_recv() {
                let sent = match input {
                    ShellInput::Data(data) => pty.write(&data).await,
                    ShellInput::Resize(cols, rows) => pty.resize(cols as u32, rows as u32).await,
                };
                if sent.is_err() {
                    break 'session;
                }
            }
            // `read` gives up after a few milliseconds, so input is never kept waiting.
            match pty.read(&mut buf).await {
                Ok(0) => {}
                Ok(n) => emitter.emit_json(&output_event, serde_json::json!(&buf[..n])),
                Err(_) => break,
            }
        }
        emitter.emit_json(&format!("pty-exit-{session_id}"), serde_json::Value::Null);
        task_cancel.cancel();
    });
    ShellHandle { input, cancel }
}

#[derive(Default)]
pub struct ShellManager {
    sessions: Mutex<HashMap<String, ShellHandle>>,
}

pub type SharedShellManager = Arc<ShellManager>;

impl ShellManager {
    pub async fn insert(&self, session_id: &str, handle: ShellHandle) {
        if let Some(previous) = self
            .sessions
            .lock()
            .await
            .insert(session_id.to_string(), handle)
        {
            previous.cancel.cancel();
        }
    }

    pub async fn send(&self, session_id: &str, input: ShellInput) -> Result<(), String> {
        let sender = self
            .sessions
            .lock()
            .await
            .get(session_id)
            .map(|handle| handle.input.clone());
        match sender {
            Some(sender) => sender
                .send(input)
                .await
                .map_err(|_| "The terminal has closed".to_string()),
            None => Ok(()),
        }
    }

    pub async fn close(&self, session_id: &str) {
        if let Some(handle) = self.sessions.lock().await.remove(session_id) {
            handle.cancel.cancel();
        }
    }
}
