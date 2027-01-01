use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct PipelineRun {
    pub id: String,
    pub cluster_id: String,
    pub version: String,
    /// `deploy`, `rollback` or `step` (one step run again)
    pub kind: String,
    /// `running`, `success`, `failed` or `stopped`
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct PipelineStep {
    pub run_id: String,
    pub step_id: String,
    pub position: i64,
    pub name: String,
    /// `pending`, `running`, `success`, `failed` or `skipped`
    pub status: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub log: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RunPage {
    pub runs: Vec<PipelineRun>,
    pub total: i64,
}

#[derive(Debug, Serialize)]
pub struct RunDetail {
    pub run: PipelineRun,
    pub steps: Vec<PipelineStep>,
    /// The step this run can be continued from, when it can be.
    pub continue_from: Option<String>,
}

/// Sent as `pipeline:<run id>` while a run is in progress.
#[derive(Debug, Clone, Serialize)]
pub struct PipelineEvent {
    pub step_id: Option<String>,
    pub status: Option<String>,
    pub line: Option<String>,
    /// The run has ended; `status` is its result.
    pub done: bool,
    pub error: Option<String>,
}
