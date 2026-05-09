use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
pub struct DeployLogEvent {
    pub deployment_id: String,
    pub line: String,
    pub done: bool,
    pub success: bool,
}

pub fn emit(app: &AppHandle, deployment_id: &str, line: &str, done: bool, success: bool) {
    let _ = app.emit(
        "deploy-log",
        DeployLogEvent {
            deployment_id: deployment_id.to_string(),
            line: line.to_string(),
            done,
            success,
        },
    );
}
