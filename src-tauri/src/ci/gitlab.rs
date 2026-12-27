//! GitLab pipelines, on gitlab.com or a GitLab of one's own.
//! https://docs.gitlab.com/api/pipelines/ and https://docs.gitlab.com/api/jobs/

use crate::ci::host::{exists, read, send, time, Answer, CiHost, Failure, RUNS};
use crate::ci::log::{self, label, Log};
use crate::ci::model::{CiState, Job, JobAction, Run, Workflow};
use crate::git::providers::{encode, rows, text, GitLab};
use async_trait::async_trait;
use reqwest::{Method, RequestBuilder};
use serde_json::{json, Value};

const READ: &str = "the scope read_api, and a role in the project that can see its pipelines";
const WRITE: &str = "the scope api, and a role in the project that may run pipelines on this branch";
const CONFIG: &str = ".gitlab-ci.yml";

fn state(status: &str) -> CiState {
    match status {
        "success" => CiState::Passed,
        "failed" | "canceled" => CiState::Failed,
        // `[skip ci]`: nothing ran.
        "skipped" => CiState::None,
        // Also `manual`: it goes on when somebody starts the next job.
        _ => CiState::Running,
    }
}

fn state_of(entry: &Value) -> CiState {
    state(entry["status"].as_str().unwrap_or_default())
}

fn id(entry: &Value) -> String {
    entry["id"].as_u64().map(|id| id.to_string()).unwrap_or_default()
}

/// The last pipeline of each branch or tag.
fn newest_per_ref(pipelines: &[Value]) -> Vec<CiState> {
    let mut newest: Vec<&Value> = Vec::new();
    for pipeline in pipelines {
        match newest.iter_mut().find(|known| known["ref"] == pipeline["ref"]) {
            Some(known) if known["id"].as_u64() < pipeline["id"].as_u64() => *known = pipeline,
            Some(_) => {}
            None => newest.push(pipeline),
        }
    }
    newest.into_iter().map(state_of).collect()
}

fn run(entry: &Value) -> Run {
    let state = state_of(entry);
    let status = entry["status"].as_str().unwrap_or_default();
    Run {
        id: id(entry),
        name: label(entry["name"].as_str().filter(|name| !name.is_empty()).unwrap_or("Pipeline")),
        number: id(entry),
        title: String::new(),
        commit: text(&entry["sha"]),
        branch: label(&text(&entry["ref"])),
        state,
        detail: label(status),
        stopped: status == "canceled",
        started_at: time(&entry["created_at"]),
        finished_at: time(&entry["updated_at"]).filter(|_| state != CiState::Running),
        url: text(&entry["web_url"]),
        workflow: String::new(),
        // GitLab repeats only jobs that failed or were cancelled.
        can_rerun: state == CiState::Failed,
        can_cancel: state == CiState::Running && status != "canceling",
    }
}

fn job(entry: &Value) -> Job {
    let status = entry["status"].as_str().unwrap_or_default();
    let done = matches!(status, "success" | "failed" | "canceled");
    let allowed = status == "failed" && entry["allow_failure"] == true;
    Job {
        id: id(entry),
        name: label(&text(&entry["name"])),
        stage: label(&text(&entry["stage"])),
        state: state(status),
        detail: if allowed { "failed (allowed)".to_string() } else { label(status) },
        started_at: time(&entry["started_at"]),
        finished_at: time(&entry["finished_at"]),
        steps: Vec::new(),
        has_log: !entry["started_at"].is_null(),
        action: match status {
            "manual" => Some(JobAction::Start),
            _ => done.then_some(JobAction::Rerun),
        },
    }
}

impl GitLab {
    fn of(&self, method: Method, repo: &str, path: &str) -> RequestBuilder {
        self.request(method, &format!("/projects/{}{path}", encode(repo)))
    }

    async fn ask(&self, repo: &str, path: &str) -> Answer<Value> {
        read(self.of(Method::GET, repo, path), READ).await
    }

    async fn tell(&self, repo: &str, path: &str) -> Answer<()> {
        send(self.of(Method::POST, repo, path), WRITE).await.map(|_| ())
    }

    async fn is_off(&self, repo: &str) -> Answer<bool> {
        Ok(self.ask(repo, "").await?["builds_access_level"] == "disabled")
    }
}

#[async_trait]
impl CiHost for GitLab {
    async fn commit_status(&self, repo: &str, commit: &str, branch: Option<&str>) -> Answer<CiState> {
        let branch = branch.map(|branch| format!("&ref={}", encode(branch))).unwrap_or_default();
        match self.ask(repo, &format!("/pipelines?sha={commit}&per_page=100{branch}")).await {
            Ok(pipelines) => Ok(CiState::together(&newest_per_ref(rows(&pipelines)))),
            // The answer is the same for a project whose CI is turned off.
            Err(e) if e.status == Some(403) => if self.is_off(repo).await? { Ok(CiState::None) } else { Err(e) },
            Err(e) => Err(e),
        }
    }

    async fn has_ci(&self, repo: &str, commit: &str) -> Answer<bool> {
        let project = self.ask(repo, "").await?;
        if project["builds_access_level"] == "disabled" {
            return Ok(false);
        }
        let elsewhere = project["ci_config_path"].as_str().is_some_and(|path| !path.is_empty() && path != CONFIG);
        if elsewhere || !rows(&self.ask(repo, "/pipelines?per_page=1").await?).is_empty() {
            return Ok(true);
        }
        let file = format!("/repository/files/{}?ref={commit}", encode(CONFIG));
        exists(self.of(Method::GET, repo, &file), READ).await
    }

    async fn runs(&self, repo: &str, branch: Option<&str>) -> Answer<Vec<Run>> {
        let branch = branch.map(|branch| format!("&ref={}", encode(branch))).unwrap_or_default();
        Ok(rows(&self.ask(repo, &format!("/pipelines?per_page={RUNS}{branch}")).await?).iter().map(run).collect())
    }

    async fn jobs(&self, repo: &str, run: &str) -> Answer<Vec<Job>> {
        let jobs = self.ask(repo, &format!("/pipelines/{run}/jobs?per_page=100")).await?;
        // The newest come first; the first stage is wanted on top.
        Ok(rows(&jobs).iter().rev().map(job).collect())
    }

    async fn job_log(&self, repo: &str, _run: &str, job: &str) -> Answer<Log> {
        log::read(send(self.of(Method::GET, repo, &format!("/jobs/{job}/trace")), READ).await?).await
    }

    async fn workflows(&self, _repo: &str) -> Answer<Vec<Workflow>> {
        Ok(Vec::new())
    }

    async fn start(&self, repo: &str, branch: &str, _workflow: Option<&str>) -> Answer<()> {
        let request = self.of(Method::POST, repo, "/pipeline").json(&json!({ "ref": branch }));
        send(request, WRITE)
            .await
            .map(|_| ())
            .map_err(|e| e.explain(400, "Its rules may leave no job for a pipeline that is started by hand."))
    }

    async fn rerun(&self, repo: &str, run: &str) -> Answer<()> {
        self.tell(repo, &format!("/pipelines/{run}/retry")).await
    }

    async fn cancel(&self, repo: &str, run: &str) -> Answer<()> {
        self.tell(repo, &format!("/pipelines/{run}/cancel")).await
    }

    async fn run_job(&self, repo: &str, _run: &str, job: &str, action: JobAction) -> Answer<()> {
        let action = match action {
            JobAction::Rerun => "retry",
            JobAction::Start => "play",
        };
        self.tell(repo, &format!("/jobs/{job}/{action}"))
            .await
            .map_err(|e: Failure| e.explain(400, "This job cannot be started now."))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ci/gitlab.rs"]
mod tests;
