use crate::ssh::SshSession;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

pub type SessionManager = Arc<Mutex<HashMap<String, SshSession>>>;

pub fn create_session_manager() -> SessionManager {
    Arc::new(Mutex::new(HashMap::new()))
}
