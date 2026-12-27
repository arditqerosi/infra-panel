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
