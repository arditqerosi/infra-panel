//! Work that goes on on a server while nobody looks: only one of a kind at a time on each server,
//! and what is known of it now.

use crate::events::Emit;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Success,
    Failed,
}

pub(crate) trait Run: Clone + PartialEq + Serialize {
    /// What the screen listens to.
    const EVENT: &'static str;
    fn server_id(&self) -> &str;
    fn status(&self) -> Status;
}

/// The last run of each server since the app was opened.
pub(crate) struct Runs<T>(Mutex<HashMap<String, T>>);

impl<T: Run> Runs<T> {
    pub fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }

    pub fn known(&self, server_id: &str) -> Option<T> {
        self.0.lock().ok()?.get(server_id).cloned()
    }

    pub fn is_running(&self, server_id: &str) -> bool {
        self.known(server_id).is_some_and(|run| run.status() == Status::Running)
    }

    /// False when one is known to run already.
    pub fn claim(&self, run: T) -> bool {
        let Ok(mut runs) = self.0.lock() else { return false };
        if runs.get(run.server_id()).is_some_and(|run| run.status() == Status::Running) {
            return false;
        }
        runs.insert(run.server_id().to_string(), run);
        true
    }

    pub fn release(&self, server_id: &str) {
        if let Ok(mut runs) = self.0.lock() {
            runs.remove(server_id);
        }
    }

    /// Tells the screen, but only when something changed.
    pub fn update(&self, app: &impl Emit, server_id: &str, change: impl FnOnce(&mut T)) {
        let Ok(mut runs) = self.0.lock() else { return };
        let Some(run) = runs.get_mut(server_id) else { return };
        let before = run.clone();
        change(run);
        if *run != before {
            if let Ok(run) = serde_json::to_value(run) {
                app.emit_json(T::EVENT, run);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/server/runs.rs"]
mod tests;
