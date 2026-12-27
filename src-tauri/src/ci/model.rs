use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CiState {
    Passed,
    /// Also cancelled or timed out: it did not pass.
    Failed,
    /// Also queued, or waiting for a person.
    Running,
    None,
}

impl CiState {
    /// One answer for all that ran for a commit.
    pub fn together(states: &[CiState]) -> CiState {
        [CiState::Failed, CiState::Running, CiState::Passed]
            .into_iter()
            .find(|state| states.contains(state))
            .unwrap_or(CiState::None)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub id: String,
    /// What the host calls it: the workflow or the pipeline.
    pub name: String,
    pub number: String,
    /// Of the commit, where the host sends it along.
    pub title: String,
    pub commit: String,
    pub branch: String,
    pub state: CiState,
    /// The host's own word for the state.
    pub detail: String,
    /// A person or a newer run ended it: not a failure to report.
    #[serde(skip)]
    pub stopped: bool,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub url: String,
    /// GitHub: the workflow it belongs to. Empty for the others.
    pub workflow: String,
    pub can_rerun: bool,
    pub can_cancel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobAction {
    Rerun,
    /// It waits for a person.
    Start,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub stage: String,
    pub state: CiState,
    pub detail: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// Only GitHub tells how each step went.
    pub steps: Vec<Step>,
    pub has_log: bool,
    pub action: Option<JobAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub name: String,
    pub state: CiState,
    pub detail: String,
}

/// What can be started by itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub path: String,
}
