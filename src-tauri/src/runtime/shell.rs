//! Interactive terminals into a pod or a container. Output goes to the window as
//! `pty-output-<session>` (the event the SSH terminal already uses), input comes back here.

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
