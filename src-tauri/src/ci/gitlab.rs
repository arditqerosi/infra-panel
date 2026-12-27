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
mod tests {
    use super::*;
    use crate::ci::testing::{serve, Host, Reply};
    use reqwest::Client;

    fn gitlab(host: &Host) -> GitLab {
        GitLab { client: Client::new(), address: host.address.clone(), token: "t0ken".into() }
    }

    #[test]
    fn every_status_of_a_pipeline_has_a_meaning() {
        for status in ["created", "waiting_for_resource", "preparing", "waiting_for_callback", "pending", "running", "canceling", "manual", "scheduled"] {
            assert_eq!(state(status), CiState::Running, "{status}");
        }
        assert_eq!(state("success"), CiState::Passed);
        assert_eq!(state("failed"), CiState::Failed);
        assert_eq!(state("canceled"), CiState::Failed);
        assert_eq!(state("skipped"), CiState::None);
    }

    #[tokio::test]
    async fn the_newest_pipeline_of_the_branch_counts() {
        let host = serve(vec![(
            "GET /api/v4/projects/team%2Fshop/pipelines?sha=abc&per_page=100&ref=main ",
            Reply::ok(r#"[{"id":2,"ref":"main","status":"success"},{"id":1,"ref":"main","status":"failed"}]"#),
        )])
        .await;
        assert_eq!(gitlab(&host).commit_status("team/shop", "abc", Some("main")).await, Ok(CiState::Passed));
        assert!(host.asked()[0].to_lowercase().contains("authorization: bearer t0ken"));
    }

    #[tokio::test]
    async fn a_project_without_ci_is_told_from_a_token_without_rights() {
        let refused = ("GET /api/v4/projects/team%2Fshop/pipelines", Reply::status(403, "{}"));
        let host = serve(vec![refused.clone(), ("GET /api/v4/projects/team%2Fshop ", Reply::ok(r#"{"builds_access_level":"disabled"}"#))]).await;
        assert_eq!(gitlab(&host).commit_status("team/shop", "abc", None).await, Ok(CiState::None));
        assert_eq!(gitlab(&host).has_ci("team/shop", "abc").await, Ok(false));
        let host = serve(vec![refused, ("GET /api/v4/projects/team%2Fshop ", Reply::ok(r#"{"builds_access_level":"enabled"}"#))]).await;
        let error = gitlab(&host).commit_status("team/shop", "abc", None).await.unwrap_err();
        assert!(error.refused && error.text.contains("read_api"), "{error:?}");
    }

    #[tokio::test]
    async fn ci_is_there_with_a_pipeline_or_its_file() {
        let project = ("GET /api/v4/projects/team%2Fshop ", Reply::ok(r#"{"builds_access_level":"enabled","ci_config_path":""}"#));
        let none = ("GET /api/v4/projects/team%2Fshop/pipelines?per_page=1", Reply::ok("[]"));
        for (replies, expected) in [
            (vec![project.clone(), none.clone()], false),
            (vec![project.clone(), none, ("GET /api/v4/projects/team%2Fshop/repository/files/.gitlab-ci.yml?ref=abc", Reply::ok("{}"))], true),
            (vec![project, ("GET /api/v4/projects/team%2Fshop/pipelines?per_page=1", Reply::ok(r#"[{"id":1}]"#))], true),
            (vec![("GET /api/v4/projects/team%2Fshop ", Reply::ok(r#"{"ci_config_path":"ci/main.yml"}"#))], true),
        ] {
            let host = serve(replies).await;
            assert_eq!(gitlab(&host).has_ci("team/shop", "abc").await, Ok(expected), "{:?}", host.asked());
        }
    }

    #[tokio::test]
    async fn runs_jobs_and_actions() {
        let host = serve(vec![
            (
                "GET /api/v4/projects/team%2Fshop/pipelines?per_page=30 ",
                Reply::ok(r#"[{"id":9,"sha":"abc","ref":"main","status":"manual","name":null,"created_at":"2026-01-01T10:00:00Z","updated_at":"2026-01-01T10:01:00Z"}]"#),
            ),
            (
                "GET /api/v4/projects/team%2Fshop/pipelines/9/jobs",
                Reply::ok(r#"[{"id":3,"name":"deploy","stage":"deploy","status":"manual","started_at":null},{"id":2,"name":"lint","stage":"test","status":"failed","allow_failure":true,"started_at":"x"}]"#),
            ),
            ("GET /api/v4/projects/team%2Fshop/jobs/2/trace", Reply::ok("section_start:1:test\r\u{1b}[0Kbroken")),
            ("POST /api/v4/projects/team%2Fshop/jobs/3/play", Reply::ok("{}")),
            ("POST /api/v4/projects/team%2Fshop/pipelines/9/cancel", Reply::ok("{}")),
            ("POST /api/v4/projects/team%2Fshop/pipelines/9/retry", Reply::status(403, r#"{"error":"insufficient_scope"}"#)),
            ("POST /api/v4/projects/team%2Fshop/pipeline ", Reply::status(201, "{}")),
        ])
        .await;
        let gitlab = gitlab(&host);
        let runs = gitlab.runs("team/shop", None).await.unwrap();
        assert_eq!((runs[0].state, runs[0].can_cancel, runs[0].finished_at.as_ref()), (CiState::Running, true, None));
        let jobs = gitlab.jobs("team/shop", "9").await.unwrap();
        assert_eq!((jobs[0].name.as_str(), jobs[0].detail.as_str(), jobs[0].has_log), ("lint", "failed (allowed)", true));
        assert_eq!((jobs[1].action, jobs[1].has_log), (Some(JobAction::Start), false));
        assert_eq!(gitlab.job_log("team/shop", "9", "2").await.unwrap().text, "broken");
        gitlab.run_job("team/shop", "9", "3", JobAction::Start).await.unwrap();
        gitlab.cancel("team/shop", "9").await.unwrap();
        assert!(gitlab.rerun("team/shop", "9").await.unwrap_err().text.contains("the scope api"));
        gitlab.start("team/shop", "main", None).await.unwrap();
        assert!(host.asked().last().unwrap().ends_with(r#"{"ref":"main"}"#));
    }
}
