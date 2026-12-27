//! GitHub Actions, and what other services report on a commit.
//! https://docs.github.com/en/rest/actions and https://docs.github.com/en/rest/commits/statuses

use crate::ci::host::{read, send, time, Answer, CiHost, Failure, RUNS};
use crate::ci::log::{self, label, Log};
use crate::ci::model::{CiState, Job, JobAction, Run, Step, Workflow};
use crate::git::providers::{encode, rows, text, GitHub};
use async_trait::async_trait;
use reqwest::Method;
use serde_json::{json, Value};

const READ_RUNS: &str = "\"Actions: read\" (fine-grained token) or the scope repo (classic token)";
const READ_STATUSES: &str = "\"Commit statuses: read\" (fine-grained token) or the scope repo (classic token)";
const READ_FILES: &str = "\"Contents: read\" (fine-grained token) or the scope repo (classic token)";
const WRITE_RUNS: &str = "\"Actions: read and write\" (fine-grained token) or the scope repo (classic token)";
const TOO_OLD: &str = "GitHub also refuses to run something again after 30 days.";
/// Commits before this one, to see whether another service reports on this repository.
const LOOK_BACK: usize = 3;
const WORKFLOWS: &str = ".github/workflows";

fn state(status: &str, conclusion: &str) -> CiState {
    match (status, conclusion) {
        // `action_required`: somebody has to allow it first.
        ("completed", "action_required") => CiState::Running,
        // As GitHub counts them for a protected branch.
        ("completed", "success" | "neutral" | "skipped") => CiState::Passed,
        ("completed", _) => CiState::Failed,
        _ => CiState::Running,
    }
}

fn state_of(entry: &Value) -> CiState {
    state(entry["status"].as_str().unwrap_or_default(), entry["conclusion"].as_str().unwrap_or_default())
}

fn status_state(status: &Value) -> CiState {
    match status["state"].as_str().unwrap_or_default() {
        "success" => CiState::Passed,
        "failure" | "error" => CiState::Failed,
        _ => CiState::Running,
    }
}

fn detail(entry: &Value) -> String {
    label(entry["conclusion"].as_str().or(entry["status"].as_str()).unwrap_or_default())
}

fn id(entry: &Value) -> String {
    entry["id"].as_u64().map(|id| id.to_string()).unwrap_or_default()
}

/// The last run of each workflow: a newer one takes the place of one that failed.
fn newest_per_workflow(runs: &[Value]) -> Vec<CiState> {
    let mut newest: Vec<&Value> = Vec::new();
    for run in runs {
        match newest.iter_mut().find(|known| known["workflow_id"] == run["workflow_id"]) {
            Some(known) if known["id"].as_u64() < run["id"].as_u64() => *known = run,
            Some(_) => {}
            None => newest.push(run),
        }
    }
    newest.into_iter().map(state_of).collect()
}

fn run(entry: &Value) -> Run {
    let done = entry["status"] == "completed";
    Run {
        id: id(entry),
        name: label(entry["name"].as_str().unwrap_or("Workflow")),
        number: entry["run_number"].as_u64().map(|n| n.to_string()).unwrap_or_default(),
        title: label(&text(&entry["display_title"])),
        commit: text(&entry["head_sha"]),
        branch: label(&text(&entry["head_branch"])),
        state: state_of(entry),
        detail: detail(entry),
        stopped: entry["conclusion"] == "cancelled",
        started_at: time(&entry["run_started_at"]).or_else(|| time(&entry["created_at"])),
        finished_at: time(&entry["updated_at"]).filter(|_| done),
        url: text(&entry["html_url"]),
        workflow: entry["workflow_id"].as_u64().map(|id| id.to_string()).unwrap_or_default(),
        can_rerun: done,
        can_cancel: !done,
    }
}

fn job(entry: &Value) -> Job {
    let done = entry["status"] == "completed";
    let skipped = entry["conclusion"] == "skipped";
    Job {
        id: id(entry),
        name: label(&text(&entry["name"])),
        stage: String::new(),
        state: if skipped { CiState::None } else { state_of(entry) },
        detail: detail(entry),
        started_at: time(&entry["started_at"]),
        finished_at: time(&entry["completed_at"]),
        steps: rows(&entry["steps"])
            .iter()
            .map(|step| Step {
                name: label(&text(&step["name"])),
                state: if step["conclusion"] == "skipped" { CiState::None } else { state_of(step) },
                detail: detail(step),
            })
            .collect(),
        has_log: done && !skipped,
        action: done.then_some(JobAction::Rerun),
    }
}

/// Dependabot's own workflow never runs for a push.
fn counts(workflow: &Value) -> bool {
    !workflow["path"].as_str().unwrap_or_default().starts_with("dynamic/dependabot")
}

impl GitHub {
    async fn ask(&self, path: &str, needs: &str) -> Answer<Value> {
        read(self.request(Method::GET, path), needs).await
    }

    async fn tell(&self, path: &str) -> Answer<()> {
        send(self.request(Method::POST, path), WRITE_RUNS)
            .await
            .map(|_| ())
            .map_err(|e| e.explain(403, TOO_OLD).explain(409, "The run is over, or it is being changed already."))
    }

    async fn all_workflows(&self, repo: &str) -> Answer<Vec<Value>> {
        let answer = self.ask(&format!("/repos/{repo}/actions/workflows?per_page=100"), READ_RUNS).await?;
        Ok(rows(&answer["workflows"]).to_vec())
    }

    /// What services other than GitHub Actions say about a commit.
    async fn other_services(&self, repo: &str, commit: &str) -> Answer<Vec<CiState>> {
        // Its own `state` is "pending" when there is nothing at all.
        let statuses = self.ask(&format!("/repos/{repo}/commits/{commit}/status?per_page=100"), READ_STATUSES).await?;
        let mut states: Vec<CiState> = rows(&statuses["statuses"]).iter().map(status_state).collect();
        // No right of a fine-grained token opens the checks of a private repository.
        match self.ask(&format!("/repos/{repo}/commits/{commit}/check-runs?per_page=100"), READ_RUNS).await {
            Ok(checks) => states.extend(
                rows(&checks["check_runs"])
                    .iter()
                    // Those of Actions are the workflow runs.
                    .filter(|check| check["app"]["slug"] != "github-actions")
                    .map(state_of),
            ),
            Err(e) if e.refused => {}
            Err(e) => return Err(e),
        }
        Ok(states)
    }

    /// GitHub knows a new workflow only once it ran.
    async fn has_unknown_workflow(&self, repo: &str, commit: &str, known: &[Value]) -> Answer<bool> {
        let path = format!("/repos/{repo}/contents/{WORKFLOWS}?ref={commit}");
        let files = match self.ask(&path, READ_FILES).await {
            Err(e) if e.status == Some(404) => return Ok(false),
            answer => answer?,
        };
        Ok(rows(&files).iter().filter_map(|file| file["path"].as_str()).any(|path| {
            (path.ends_with(".yml") || path.ends_with(".yaml")) && !known.iter().any(|workflow| workflow["path"] == path)
        }))
    }
}

#[async_trait]
impl CiHost for GitHub {
    async fn commit_status(&self, repo: &str, commit: &str, branch: Option<&str>) -> Answer<CiState> {
        let branch = branch.map(|branch| format!("&branch={}", encode(branch))).unwrap_or_default();
        let runs = self
            .ask(&format!("/repos/{repo}/actions/runs?head_sha={commit}&per_page=100{branch}"), READ_RUNS)
            .await?;
        let mut states = newest_per_workflow(rows(&runs["workflow_runs"]));
        states.extend(self.other_services(repo, commit).await?);
        Ok(CiState::together(&states))
    }

    async fn has_ci(&self, repo: &str, commit: &str) -> Answer<bool> {
        let workflows = self.all_workflows(repo).await?;
        if workflows.iter().any(|workflow| workflow["state"] == "active" && counts(workflow)) {
            return Ok(true);
        }
        if self.has_unknown_workflow(repo, commit, &workflows).await? {
            return Ok(true);
        }
        let commits = self.ask(&format!("/repos/{repo}/commits?sha={commit}&per_page={}", LOOK_BACK + 1), READ_FILES).await?;
        for earlier in rows(&commits).iter().skip(1) {
            if !self.other_services(repo, &text(&earlier["sha"])).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn runs(&self, repo: &str, branch: Option<&str>) -> Answer<Vec<Run>> {
        let branch = branch.map(|branch| format!("&branch={}", encode(branch))).unwrap_or_default();
        let runs = self.ask(&format!("/repos/{repo}/actions/runs?per_page={RUNS}{branch}"), READ_RUNS).await?;
        Ok(rows(&runs["workflow_runs"]).iter().map(run).collect())
    }

    async fn jobs(&self, repo: &str, run: &str) -> Answer<Vec<Job>> {
        let jobs = self.ask(&format!("/repos/{repo}/actions/runs/{run}/jobs?per_page=100"), READ_RUNS).await?;
        Ok(rows(&jobs["jobs"]).iter().map(job).collect())
    }

    async fn job_log(&self, repo: &str, _run: &str, job: &str) -> Answer<Log> {
        // Leads to a file on another host, which is asked without the token.
        let request = self.request(Method::GET, &format!("/repos/{repo}/actions/jobs/{job}/logs"));
        log::read(send(request, READ_RUNS).await?).await
    }

    async fn workflows(&self, repo: &str) -> Answer<Vec<Workflow>> {
        Ok(self
            .all_workflows(repo)
            .await?
            .iter()
            .filter(|workflow| workflow["state"] == "active" && workflow["path"].as_str().is_some_and(|path| path.starts_with(WORKFLOWS)))
            .map(|workflow| Workflow {
                id: id(workflow),
                name: label(&text(&workflow["name"])),
                path: label(&text(&workflow["path"])),
            })
            .collect())
    }

    async fn start(&self, repo: &str, branch: &str, workflow: Option<&str>) -> Answer<()> {
        let workflow = workflow.ok_or_else(|| Failure::other("Choose the workflow to start"))?;
        let request = self
            .request(Method::POST, &format!("/repos/{repo}/actions/workflows/{workflow}/dispatches"))
            .json(&json!({ "ref": branch }));
        send(request, WRITE_RUNS).await.map(|_| ()).map_err(|e| {
            e.explain(
                422,
                "A workflow can only be started when it has the trigger workflow_dispatch on this branch and needs no input. Another one can be run again.",
            )
        })
    }

    /// Only the jobs that failed when some did, and those that depend on them.
    async fn rerun(&self, repo: &str, run: &str) -> Answer<()> {
        let path = format!("/repos/{repo}/actions/runs/{run}");
        let passed = state_of(&self.ask(&path, READ_RUNS).await?) == CiState::Passed;
        self.tell(&format!("{path}/{}", if passed { "rerun" } else { "rerun-failed-jobs" })).await
    }

    async fn cancel(&self, repo: &str, run: &str) -> Answer<()> {
        self.tell(&format!("/repos/{repo}/actions/runs/{run}/cancel")).await
    }

    async fn run_job(&self, repo: &str, _run: &str, job: &str, action: JobAction) -> Answer<()> {
        match action {
            JobAction::Rerun => self.tell(&format!("/repos/{repo}/actions/jobs/{job}/rerun")).await,
            JobAction::Start => Err(Failure::other("A waiting job is allowed on GitHub's own page")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::testing::{serve, Host, Reply};
    use reqwest::Client;

    fn github(host: &Host) -> GitHub {
        GitHub { client: Client::new(), api: host.address.clone(), token: "t0ken".into() }
    }

    #[test]
    fn every_state_of_a_run_has_a_meaning() {
        for (status, conclusion, expected) in [
            ("queued", "", CiState::Running),
            ("in_progress", "", CiState::Running),
            ("waiting", "", CiState::Running),
            ("requested", "", CiState::Running),
            ("pending", "", CiState::Running),
            ("completed", "success", CiState::Passed),
            ("completed", "neutral", CiState::Passed),
            ("completed", "skipped", CiState::Passed),
            ("completed", "failure", CiState::Failed),
            ("completed", "cancelled", CiState::Failed),
            ("completed", "timed_out", CiState::Failed),
            ("completed", "startup_failure", CiState::Failed),
            ("completed", "stale", CiState::Failed),
            ("completed", "something new", CiState::Failed),
            ("completed", "action_required", CiState::Running),
        ] {
            assert_eq!(state(status, conclusion), expected, "{status} {conclusion}");
        }
    }

    #[tokio::test]
    async fn a_commit_passed_when_everything_that_ran_for_it_did() {
        let runs = |body: &str| ("GET /repos/me/shop/actions/runs?head_sha=abc&per_page=100&branch=main ", Reply::ok(body));
        let statuses = |body: &str| ("GET /repos/me/shop/commits/abc/status", Reply::ok(body));
        let checks = |body: &str| ("GET /repos/me/shop/commits/abc/check-runs", Reply::ok(body));
        let refused = ("GET /repos/me/shop/commits/abc/check-runs", Reply::status(403, "{}"));
        let passed = r#"{"workflow_runs":[{"id":1,"workflow_id":7,"status":"completed","conclusion":"success"}]}"#;
        // The second workflow failed first, then a newer run of it passed.
        let again = r#"{"workflow_runs":[{"id":3,"workflow_id":7,"status":"completed","conclusion":"success"},{"id":2,"workflow_id":7,"status":"completed","conclusion":"failure"}]}"#;
        let nothing = r#"{"state":"pending","statuses":[]}"#;
        for (replies, expected) in [
            (vec![runs(passed), statuses(nothing), refused.clone()], CiState::Passed),
            (vec![runs(again), statuses(nothing), refused.clone()], CiState::Passed),
            (vec![runs("{\"workflow_runs\":[]}"), statuses(nothing), refused.clone()], CiState::None),
            (vec![runs(passed), statuses(r#"{"statuses":[{"state":"pending"}]}"#), refused.clone()], CiState::Running),
            (vec![runs(passed), statuses(r#"{"statuses":[{"state":"error"}]}"#), refused.clone()], CiState::Failed),
            (
                vec![runs(passed), statuses(nothing), checks(r#"{"check_runs":[{"app":{"slug":"other"},"status":"completed","conclusion":"failure"}]}"#)],
                CiState::Failed,
            ),
        ] {
            let host = serve(replies).await;
            assert_eq!(github(&host).commit_status("me/shop", "abc", Some("main")).await, Ok(expected));
        }
    }

    #[tokio::test]
    async fn no_ci_means_no_workflow_and_no_other_service() {
        let none = ("GET /repos/me/shop/actions/workflows", Reply::ok(r#"{"workflows":[]}"#));
        let commits = ("GET /repos/me/shop/commits?sha=abc", Reply::ok(r#"[{"sha":"abc"},{"sha":"old"}]"#));
        let quiet = ("GET /repos/me/shop/commits/old/status", Reply::ok(r#"{"statuses":[]}"#));
        for (replies, expected) in [
            (vec![none.clone(), commits.clone(), quiet], false),
            (vec![("GET /repos/me/shop/actions/workflows", Reply::ok(r#"{"workflows":[{"path":".github/workflows/ci.yml","state":"active"}]}"#))], true),
            // The commit brings the first workflow.
            (vec![none.clone(), ("GET /repos/me/shop/contents/.github/workflows?ref=abc", Reply::ok(r#"[{"path":".github/workflows/ci.yml"}]"#))], true),
            // Another service reported on the commit before.
            (vec![none, commits, ("GET /repos/me/shop/commits/old/status", Reply::ok(r#"{"statuses":[{"state":"success"}]}"#))], true),
        ] {
            let host = serve(replies).await;
            assert_eq!(github(&host).has_ci("me/shop", "abc").await, Ok(expected), "{:?}", host.asked());
        }
    }

    #[tokio::test]
    async fn the_token_does_not_follow_to_the_host_of_the_log() {
        let files = serve(vec![("GET /file", Reply::ok("\u{1b}[31mbroken\u{1b}[0m"))]).await;
        let host = serve(vec![(
            "GET /repos/me/shop/actions/jobs/5/logs",
            Reply::status(302, "").header("Location", &format!("{}/file", files.address)),
        )])
        .await;
        let log = github(&host).job_log("me/shop", "1", "5").await.unwrap();
        assert_eq!(log.text, "broken");
        assert!(host.asked()[0].to_lowercase().contains("authorization: bearer t0ken"));
        assert!(!files.asked()[0].contains("t0ken"), "{}", files.asked()[0]);
    }

    #[tokio::test]
    async fn a_refusal_names_the_missing_right() {
        let host = serve(vec![
            ("POST /repos/me/shop/actions/runs/1/cancel", Reply::status(403, r#"{"message":"t0ken is not enough"}"#)),
            ("GET /repos/me/shop/actions/runs?", Reply::status(403, "{}").header("X-RateLimit-Remaining", "0")),
        ])
        .await;
        let refused = github(&host).cancel("me/shop", "1").await.unwrap_err();
        assert!(refused.refused && refused.text.contains("Actions: read and write"), "{refused:?}");
        assert!(!refused.text.contains("t0ken"));
        let limited = github(&host).runs("me/shop", None).await.unwrap_err();
        assert!(!limited.refused && limited.text.contains("request limit"), "{limited:?}");
    }

    #[tokio::test]
    async fn runs_jobs_and_actions() {
        let host = serve(vec![
            (
                "GET /repos/me/shop/actions/runs?per_page=30&branch=main",
                Reply::ok(
                    r#"{"workflow_runs":[{"id":11,"workflow_id":7,"name":"Tests","run_number":4,"display_title":"Fix \u001b[31mit","head_sha":"abc","head_branch":"main",
                       "status":"completed","conclusion":"failure","run_started_at":"2026-01-01T10:00:00Z","updated_at":"2026-01-01T10:01:00Z","html_url":"https://github.com/me/shop/actions/runs/11"}]}"#,
                ),
            ),
            (
                "GET /repos/me/shop/actions/runs/11/jobs",
                Reply::ok(
                    r#"{"jobs":[{"id":21,"name":"unit","status":"completed","conclusion":"failure","steps":[{"name":"checkout","status":"completed","conclusion":"success"},{"name":"test","status":"completed","conclusion":"failure"}]}]}"#,
                ),
            ),
            ("GET /repos/me/shop/actions/runs/11 ", Reply::ok(r#"{"status":"completed","conclusion":"failure"}"#)),
            ("POST /repos/me/shop/actions/runs/11/rerun-failed-jobs", Reply::status(201, "{}")),
            ("POST /repos/me/shop/actions/workflows/7/dispatches", Reply::status(204, "")),
            ("POST /repos/me/shop/actions/workflows/8/dispatches", Reply::status(422, "{}")),
        ])
        .await;
        let github = github(&host);
        let runs = github.runs("me/shop", Some("main")).await.unwrap();
        assert_eq!((runs[0].title.as_str(), runs[0].state, runs[0].can_rerun, runs[0].can_cancel), ("Fix it", CiState::Failed, true, false));
        let jobs = github.jobs("me/shop", "11").await.unwrap();
        assert_eq!(jobs[0].steps.iter().map(|step| step.state).collect::<Vec<_>>(), [CiState::Passed, CiState::Failed]);
        assert!(jobs[0].has_log);
        github.rerun("me/shop", "11").await.unwrap();
        github.start("me/shop", "main", Some("7")).await.unwrap();
        assert!(host.asked().last().unwrap().ends_with(r#"{"ref":"main"}"#));
        assert!(github.start("me/shop", "main", Some("8")).await.unwrap_err().text.contains("workflow_dispatch"));
    }
}
