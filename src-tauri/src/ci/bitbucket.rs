//! Bitbucket Pipelines, and what other services report on a commit.
//! https://developer.atlassian.com/cloud/bitbucket/rest/api-group-pipelines/

use crate::ci::host::{exists, read, send, time, Answer, CiHost, Failure, RUNS};
use crate::ci::log::{self, label, Log};
use crate::ci::model::{CiState, Job, JobAction, Run, Workflow};
use crate::git::providers::{encode, rows, text, Bitbucket};
use async_trait::async_trait;
use reqwest::Method;
use serde_json::{json, Value};

const READ_REPOSITORY: &str = "the scope read:repository:bitbucket";
const READ_RUNS: &str = "the scope read:pipeline:bitbucket";
const WRITE_RUNS: &str = "the scopes read:pipeline:bitbucket and write:pipeline:bitbucket";
/// Commits before this one, to see whether another service reports on this repository.
const LOOK_BACK: usize = 3;

fn status_state(status: &Value) -> CiState {
    match status["state"].as_str().unwrap_or_default() {
        "SUCCESSFUL" => CiState::Passed,
        "FAILED" | "STOPPED" => CiState::Failed,
        _ => CiState::Running,
    }
}

/// Bitbucket's own word: the result of what is over, else where it is.
fn word(state: &Value) -> &str {
    [&state["result"]["name"], &state["stage"]["name"], &state["name"]].into_iter().find_map(Value::as_str).unwrap_or_default()
}

/// Of a pipeline or one of its steps.
fn state_of(state: &Value) -> CiState {
    match (state["name"].as_str().unwrap_or_default(), state["result"]["name"].as_str().unwrap_or_default()) {
        ("COMPLETED", "SUCCESSFUL") => CiState::Passed,
        ("COMPLETED", "NOT_RUN") => CiState::None,
        ("COMPLETED", _) => CiState::Failed,
        _ => CiState::Running,
    }
}

fn detail(state: &Value) -> String {
    label(&word(state).to_lowercase().replace('_', " "))
}

/// The same pipeline once more: of its target, only what says which one it is.
fn target_again(target: &Value) -> Option<Value> {
    if !matches!(target["type"].as_str(), Some("pipeline_ref_target" | "pipeline_commit_target")) {
        return None;
    }
    let mut again = json!({ "type": target["type"], "commit": { "type": "commit", "hash": target["commit"]["hash"] } });
    for field in ["ref_type", "ref_name"] {
        if target[field].is_string() {
            again[field] = target[field].clone();
        }
    }
    if target["selector"]["type"].is_string() {
        again["selector"] = json!({ "type": target["selector"]["type"] });
        if target["selector"]["pattern"].is_string() {
            again["selector"]["pattern"] = target["selector"]["pattern"].clone();
        }
    }
    Some(again)
}

fn run(repo: &str, entry: &Value) -> Run {
    let state = state_of(&entry["state"]);
    let number = entry["build_number"].as_u64().map(|n| n.to_string()).unwrap_or_default();
    Run {
        id: text(&entry["uuid"]),
        name: label(entry["target"]["selector"]["pattern"].as_str().unwrap_or("Pipeline")),
        title: String::new(),
        commit: text(&entry["target"]["commit"]["hash"]),
        branch: label(&text(&entry["target"]["ref_name"])),
        state,
        detail: detail(&entry["state"]),
        stopped: entry["state"]["result"]["name"] == "STOPPED",
        started_at: time(&entry["created_on"]),
        finished_at: time(&entry["completed_on"]),
        url: format!("https://bitbucket.org/{repo}/pipelines/results/{number}"),
        number,
        workflow: String::new(),
        can_rerun: state != CiState::Running && target_again(&entry["target"]).is_some(),
        can_cancel: state == CiState::Running,
    }
}

fn job(entry: &Value) -> Job {
    let state = state_of(&entry["state"]);
    let waits = matches!(entry["state"]["stage"]["name"].as_str(), Some("PAUSED" | "HALTED"));
    Job {
        id: text(&entry["uuid"]),
        name: label(entry["name"].as_str().unwrap_or("Step")),
        stage: String::new(),
        state,
        detail: detail(&entry["state"]),
        started_at: time(&entry["started_on"]),
        finished_at: time(&entry["completed_on"]),
        steps: Vec::new(),
        has_log: !entry["started_on"].is_null(),
        action: waits.then_some(JobAction::Start),
    }
}

impl Bitbucket {
    async fn ask(&self, path: &str, needs: &str) -> Answer<Value> {
        read(self.request(Method::GET, path), needs).await
    }

    async fn tell(&self, path: &str) -> Answer<()> {
        send(self.request(Method::POST, path), WRITE_RUNS)
            .await
            .map(|_| ())
            .map_err(|e| e.explain(400, "The pipeline is over already.").explain(409, "The step does not wait any more."))
    }

    async fn start_target(&self, repo: &str, target: Value) -> Answer<()> {
        let request = self.request(Method::POST, &format!("/repositories/{repo}/pipelines")).json(&json!({ "target": target }));
        send(request, WRITE_RUNS)
            .await
            .map(|_| ())
            .map_err(|e| e.explain(400, "Its bitbucket-pipelines.yml may have no pipeline for this, or Pipelines is turned off."))
    }

    async fn statuses(&self, repo: &str, commit: &str, branch: Option<&str>) -> Answer<Vec<CiState>> {
        let branch = branch.map(|branch| format!("&refname={}", encode(branch))).unwrap_or_default();
        let answer = self.ask(&format!("/repositories/{repo}/commit/{commit}/statuses?pagelen=100{branch}"), READ_REPOSITORY).await?;
        Ok(rows(&answer["values"]).iter().map(status_state).collect())
    }
}

#[async_trait]
impl CiHost for Bitbucket {
    /// Pipelines reports here like every other service.
    async fn commit_status(&self, repo: &str, commit: &str, branch: Option<&str>) -> Answer<CiState> {
        Ok(CiState::together(&self.statuses(repo, commit, branch).await?))
    }

    async fn has_ci(&self, repo: &str, commit: &str) -> Answer<bool> {
        let file = format!("/repositories/{repo}/src/{commit}/bitbucket-pipelines.yml");
        if exists(self.request(Method::GET, &file), READ_REPOSITORY).await? {
            return Ok(true);
        }
        let commits = self.ask(&format!("/repositories/{repo}/commits/{commit}?pagelen={}", LOOK_BACK + 1), READ_REPOSITORY).await?;
        for earlier in rows(&commits["values"]).iter().skip(1).take(LOOK_BACK) {
            if !self.statuses(repo, &text(&earlier["hash"]), None).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn runs(&self, repo: &str, branch: Option<&str>) -> Answer<Vec<Run>> {
        let branch = branch.map(|branch| format!("&target.branch={}", encode(branch))).unwrap_or_default();
        let answer = self.ask(&format!("/repositories/{repo}/pipelines?sort=-created_on&pagelen={RUNS}{branch}"), READ_RUNS).await?;
        Ok(rows(&answer["values"]).iter().map(|entry| run(repo, entry)).collect())
    }

    async fn jobs(&self, repo: &str, run: &str) -> Answer<Vec<Job>> {
        let answer = self.ask(&format!("/repositories/{repo}/pipelines/{}/steps?pagelen=100", encode(run)), READ_RUNS).await?;
        Ok(rows(&answer["values"]).iter().map(job).collect())
    }

    async fn job_log(&self, repo: &str, run: &str, job: &str) -> Answer<Log> {
        // Leads to a file on another host, which is asked without the token.
        let path = format!("/repositories/{repo}/pipelines/{}/steps/{}/log", encode(run), encode(job));
        log::read(send(self.request(Method::GET, &path), READ_RUNS).await?).await
    }

    async fn workflows(&self, _repo: &str) -> Answer<Vec<Workflow>> {
        Ok(Vec::new())
    }

    async fn start(&self, repo: &str, branch: &str, _workflow: Option<&str>) -> Answer<()> {
        self.start_target(repo, json!({ "type": "pipeline_ref_target", "ref_type": "branch", "ref_name": branch })).await
    }

    /// Bitbucket cannot repeat a pipeline: a new one is started for the same commit.
    async fn rerun(&self, repo: &str, run: &str) -> Answer<()> {
        let old = self.ask(&format!("/repositories/{repo}/pipelines/{}", encode(run)), READ_RUNS).await?;
        let target = target_again(&old["target"]).ok_or_else(|| Failure::other("A pipeline of a pull request can only be run again on Bitbucket's own page"))?;
        self.start_target(repo, target).await
    }

    async fn cancel(&self, repo: &str, run: &str) -> Answer<()> {
        self.tell(&format!("/repositories/{repo}/pipelines/{}/stopPipeline", encode(run))).await
    }

    async fn run_job(&self, repo: &str, run: &str, job: &str, action: JobAction) -> Answer<()> {
        match action {
            JobAction::Start => self.tell(&format!("/repositories/{repo}/pipelines/{}/steps/{}/start", encode(run), encode(job))).await,
            JobAction::Rerun => Err(Failure::other("Bitbucket can only run a whole pipeline again")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::testing::{serve, Host, Reply};
    use reqwest::Client;

    fn bitbucket(host: &Host) -> Bitbucket {
        Bitbucket { client: Client::new(), api: host.address.clone(), login: "me@example.com".into(), token: "t0ken".into() }
    }

    #[test]
    fn every_state_has_a_meaning() {
        for (word, expected) in [
            ("SUCCESSFUL", CiState::Passed),
            ("FAILED", CiState::Failed),
            ("STOPPED", CiState::Failed),
            ("INPROGRESS", CiState::Running),
        ] {
            assert_eq!(status_state(&json!({ "state": word })), expected, "{word}");
        }
        for (result, expected) in [
            ("SUCCESSFUL", CiState::Passed),
            ("FAILED", CiState::Failed),
            ("ERROR", CiState::Failed),
            ("STOPPED", CiState::Failed),
            ("EXPIRED", CiState::Failed),
            ("NOT_RUN", CiState::None),
        ] {
            assert_eq!(state_of(&json!({ "name": "COMPLETED", "result": { "name": result } })), expected, "{result}");
        }
        for name in ["PENDING", "READY", "IN_PROGRESS"] {
            assert_eq!(state_of(&json!({ "name": name })), CiState::Running, "{name}");
        }
        assert_eq!(detail(&json!({ "name": "PENDING", "stage": { "name": "PAUSED" } })), "paused");
    }

    #[tokio::test]
    async fn a_commit_and_whether_there_is_ci() {
        let statuses = |body: &str| ("GET /repositories/team/shop/commit/abc/statuses?pagelen=100&refname=main ", Reply::ok(body));
        let host = serve(vec![statuses(r#"{"values":[{"state":"SUCCESSFUL"},{"state":"INPROGRESS"}]}"#)]).await;
        assert_eq!(bitbucket(&host).commit_status("team/shop", "abc", Some("main")).await, Ok(CiState::Running));
        let host = serve(vec![statuses(r#"{"values":[]}"#)]).await;
        assert_eq!(bitbucket(&host).commit_status("team/shop", "abc", Some("main")).await, Ok(CiState::None));

        let commits = ("GET /repositories/team/shop/commits/abc", Reply::ok(r#"{"values":[{"hash":"abc"},{"hash":"old"}]}"#));
        for (replies, expected) in [
            (vec![commits.clone(), ("GET /repositories/team/shop/commit/old/statuses", Reply::ok(r#"{"values":[]}"#))], false),
            (vec![commits, ("GET /repositories/team/shop/commit/old/statuses", Reply::ok(r#"{"values":[{"state":"FAILED"}]}"#))], true),
            (vec![("GET /repositories/team/shop/src/abc/bitbucket-pipelines.yml", Reply::ok("pipelines:"))], true),
        ] {
            let host = serve(replies).await;
            assert_eq!(bitbucket(&host).has_ci("team/shop", "abc").await, Ok(expected), "{:?}", host.asked());
        }
    }

    #[tokio::test]
    async fn a_pipeline_is_started_again_for_the_same_commit() {
        let old = r#"{"target":{"type":"pipeline_ref_target","ref_type":"branch","ref_name":"main","commit":{"hash":"abc","links":{}},"selector":{"type":"custom","pattern":"deploy"}}}"#;
        let host = serve(vec![
            ("GET /repositories/team/shop/pipelines/%7B1-a%7D ", Reply::ok(old)),
            ("POST /repositories/team/shop/pipelines ", Reply::status(201, "{}")),
        ])
        .await;
        bitbucket(&host).rerun("team/shop", "{1-a}").await.unwrap();
        let asked = host.asked().pop().unwrap();
        let sent: Value = serde_json::from_str(asked.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(
            sent["target"],
            json!({ "type": "pipeline_ref_target", "ref_type": "branch", "ref_name": "main", "commit": { "type": "commit", "hash": "abc" }, "selector": { "type": "custom", "pattern": "deploy" } })
        );
        assert_eq!(target_again(&json!({ "type": "pipeline_pullrequest_target" })), None);
    }

    #[tokio::test]
    async fn runs_steps_and_a_missing_right() {
        let host = serve(vec![
            (
                "GET /repositories/team/shop/pipelines?sort=-created_on&pagelen=30&target.branch=main ",
                Reply::ok(r#"{"values":[{"uuid":"{1}","build_number":7,"state":{"name":"IN_PROGRESS","stage":{"name":"PAUSED"}},"target":{"type":"pipeline_ref_target","ref_name":"main","commit":{"hash":"abc"}}}]}"#),
            ),
            (
                "GET /repositories/team/shop/pipelines/%7B1%7D/steps",
                Reply::ok(r#"{"values":[{"uuid":"{2}","name":"Deploy","state":{"name":"PENDING","stage":{"name":"PAUSED"}},"started_on":null}]}"#),
            ),
            ("POST /repositories/team/shop/pipelines/%7B1%7D/steps/%7B2%7D/start", Reply::status(202, "{}")),
            ("POST /repositories/team/shop/pipelines/%7B1%7D/stopPipeline", Reply::status(403, "{}")),
        ])
        .await;
        let bitbucket = bitbucket(&host);
        let runs = bitbucket.runs("team/shop", Some("main")).await.unwrap();
        assert_eq!((runs[0].number.as_str(), runs[0].detail.as_str(), runs[0].can_cancel), ("7", "paused", true));
        let jobs = bitbucket.jobs("team/shop", "{1}").await.unwrap();
        assert_eq!((jobs[0].action, jobs[0].has_log), (Some(JobAction::Start), false));
        bitbucket.run_job("team/shop", "{1}", "{2}", JobAction::Start).await.unwrap();
        assert!(bitbucket.cancel("team/shop", "{1}").await.unwrap_err().text.contains("write:pipeline:bitbucket"));
    }
}
