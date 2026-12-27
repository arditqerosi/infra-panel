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
