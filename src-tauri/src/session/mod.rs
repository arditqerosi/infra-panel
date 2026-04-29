use crate::ssh::{PtySession, SshSession};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

pub type SessionManager = Arc<Mutex<HashMap<String, SshSession>>>;
pub type PtySessionManager = Arc<Mutex<HashMap<String, PtySession>>>;

pub fn create_session_manager() -> SessionManager {
    Arc::new(Mutex::new(HashMap::new()))
}

pub fn create_pty_session_manager() -> PtySessionManager {
    Arc::new(Mutex::new(HashMap::new()))
}
