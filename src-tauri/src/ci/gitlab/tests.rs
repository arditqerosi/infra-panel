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
