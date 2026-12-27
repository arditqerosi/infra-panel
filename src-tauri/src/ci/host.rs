//! What the app asks of a git host about CI. One implementation per host is beside this file.

use crate::ci::log::Log;
use crate::ci::model::{CiState, Job, JobAction, Run, Workflow};
use crate::git::providers::unreachable;
use async_trait::async_trait;
use reqwest::{RequestBuilder, Response};
use serde_json::Value;

/// The newest ones; older runs are on the host's own page.
pub const RUNS: usize = 30;

/// Why a host did not do what it was asked. The text never holds what the host wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub text: String,
    pub status: Option<u16>,
    /// It said no to this account; another account may be allowed to.
    pub refused: bool,
}

pub type Answer<T> = Result<T, Failure>;

impl Failure {
    pub fn other(text: impl Into<String>) -> Self {
        Self { text: text.into(), status: None, refused: false }
    }

    pub fn refusal(text: impl Into<String>) -> Self {
        Self { text: text.into(), status: None, refused: true }
    }

    /// Adds what this status means for one kind of request.
    pub fn explain(mut self, status: u16, hint: &str) -> Self {
        if self.status == Some(status) {
            self.text = format!("{} {hint}", self.text);
        }
        self
    }
}

#[async_trait]
pub trait CiHost: Send + Sync {
    /// Of everything that ran for the commit; with a branch, only what ran for it there.
    async fn commit_status(&self, repo: &str, commit: &str, branch: Option<&str>) -> Answer<CiState>;
    /// Asked when nothing ran for a commit: is there anything to wait for?
    async fn has_ci(&self, repo: &str, commit: &str) -> Answer<bool>;
    /// Newest first.
    async fn runs(&self, repo: &str, branch: Option<&str>) -> Answer<Vec<Run>>;
    async fn jobs(&self, repo: &str, run: &str) -> Answer<Vec<Job>>;
    async fn job_log(&self, repo: &str, run: &str, job: &str) -> Answer<Log>;
    /// Empty for a host that always starts the whole pipeline.
    async fn workflows(&self, repo: &str) -> Answer<Vec<Workflow>>;
    async fn start(&self, repo: &str, branch: &str, workflow: Option<&str>) -> Answer<()>;
    async fn rerun(&self, repo: &str, run: &str) -> Answer<()>;
    async fn cancel(&self, repo: &str, run: &str) -> Answer<()>;
    async fn run_job(&self, repo: &str, run: &str, job: &str, action: JobAction) -> Answer<()>;
}

/// `needs`: the right a token must have for this request.
pub async fn send(request: RequestBuilder, needs: &str) -> Answer<Response> {
    let answer = request.send().await.map_err(|e| Failure::other(unreachable(e)))?;
    if answer.status().is_success() {
        return Ok(answer);
    }
    let status = answer.status().as_u16();
    let header = |name: &str| answer.headers().get(name).and_then(|value| value.to_str().ok());
    let limited = status == 429 || (status == 403 && (header("x-ratelimit-remaining") == Some("0") || header("retry-after").is_some()));
    let text = match status {
        _ if limited => "The git host's request limit is reached. Try again later.".to_string(),
        401 => "The git host refused the token. It may have ended.".to_string(),
        403 => format!("The token or its user may not do this. It needs {needs}."),
        404 => format!("Not found, or the token cannot see it. It needs {needs}."),
        code => format!("The git host answered with status {code}."),
    };
    Err(Failure { text, status: Some(status), refused: !limited && matches!(status, 401 | 403 | 404) })
}

pub async fn read(request: RequestBuilder, needs: &str) -> Answer<Value> {
    send(request, needs)
        .await?
        .json()
        .await
        .map_err(|_| Failure::other("The git host's answer cannot be read"))
}

/// Whether something is there: "not found" is an answer here, not trouble.
pub async fn exists(request: RequestBuilder, needs: &str) -> Answer<bool> {
    match send(request, needs).await {
        Ok(_) => Ok(true),
        Err(e) if e.status == Some(404) => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn time(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}
