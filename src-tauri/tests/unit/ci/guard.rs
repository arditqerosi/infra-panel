use super::*;
use crate::ci::testing::{serve, Reply};
use crate::git::providers::provider;
use crate::project::model::BY_APP;

const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

async fn project(deployed_by: &str, guard: bool) -> (DbPool, Project) {
    let pool = crate::live_tests::pool().await;
    for sql in [
        "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')",
        "INSERT INTO projects (id, server_id, name, repo_url, deploy_path, created_at) VALUES ('p', 's', 'shop', 'https://git.example.com/team/shop.git', '/srv', '')",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let before = crate::project::repository::find(&pool, "p").await.unwrap();
    assert_eq!((before.deployed_by.as_str(), before.only_when_ci_passed), (BY_APP, false), "as it was before");
    let project = Project { deployed_by: deployed_by.into(), only_when_ci_passed: guard, ..before };
    (pool, project)
}

fn found(state: CiState, has_ci: bool) -> Answer<Option<Found>> {
    Ok(Some(Found { commit: COMMIT.into(), state, has_ci }))
}

#[test]
fn only_a_commit_that_passed_goes_through() {
    let decide = |found| super::decide(found, &DeployKind::Manual);
    let passed = decide(found(CiState::Passed, true)).unwrap();
    assert_eq!(passed.commit, COMMIT);
    assert_eq!(decide(found(CiState::None, false)).unwrap().commit, COMMIT, "no CI at all");
    for (answer, reason) in [
        (found(CiState::Running, true), "still runs"),
        (found(CiState::Failed, true), "did not pass"),
        (found(CiState::None, true), "did not run for aaaaaaa yet"),
        (Ok(None), "no git account"),
        (Err(Failure::other("The git host did not answer in time.")), "did not answer in time"),
        (Ok(Some(Found { commit: "$(reboot)".into(), state: CiState::Passed, has_ci: true })), "newest commit"),
    ] {
        let error = decide(answer).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn an_auto_deploy_waits_until_the_host_knows_its_commit() {
    let passed = || found(CiState::Passed, true);
    assert!(decide(passed(), &DeployKind::Auto(COMMIT.into())).is_ok());
    let error = decide(passed(), &DeployKind::Auto("b".repeat(40))).unwrap_err();
    assert!(error.contains("yet"), "{error}");
    let error = decide(found(CiState::Running, true), &DeployKind::Auto(COMMIT.into())).unwrap_err();
    assert!(error.contains("still runs"), "{error}");
}

#[tokio::test]
async fn who_has_to_ask() {
    let kinds = [DeployKind::Manual, DeployKind::Auto(COMMIT.into()), DeployKind::Planned, DeployKind::Rebuild];
    let rollback = DeployKind::Rollback(COMMIT.into());
    let (pool, off) = project(BY_APP, false).await;
    let (_, on) = project(BY_APP, true).await;
    let (_, by_ci) = project(BY_CI, false).await;
    for kind in &kinds {
        assert_eq!(is_asked(&off, kind), Ok(false));
        assert_eq!(pass(&pool, &off, kind).await, Ok(None));
        assert_eq!(is_asked(&on, kind), Ok(true));
        assert!(pass(&pool, &on, kind).await.unwrap_err().contains("no git account"));
    }
    assert_eq!(is_asked(&on, &rollback), Ok(false));
    assert_eq!(is_asked(&on, &DeployKind::Anyway), Ok(false));
    for kind in kinds.into_iter().chain([rollback, DeployKind::Anyway]) {
        assert!(is_asked(&by_ci, &kind).unwrap_err().contains("CI deploys shop"));
    }
}

#[tokio::test]
async fn the_newest_commit_of_the_branch_is_looked_up() {
    let commit = format!(r#"{{"id":"{COMMIT}"}}"#);
    let newest = ("GET /api/v4/projects/team%2Fshop/repository/commits/main ", Reply::ok(&commit));
    let pipelines = |body: &str| ("GET /api/v4/projects/team%2Fshop/pipelines?sha=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&per_page=100&ref=main ", Reply::ok(body));
    let project = ("GET /api/v4/projects/team%2Fshop ", Reply::ok("{}"));
    let earlier = |body: &str| ("GET /api/v4/projects/team%2Fshop/pipelines?per_page=1 ", Reply::ok(body));
    for (replies, state, has_ci) in [
        (vec![newest.clone(), pipelines(r#"[{"id":1,"ref":"main","status":"success"}]"#)], CiState::Passed, true),
        (vec![newest.clone(), pipelines("[]"), project.clone(), earlier("[]")], CiState::None, false),
        (vec![newest.clone(), pipelines("[]"), project, earlier(r#"[{"id":1}]"#)], CiState::None, true),
    ] {
        let host = serve(replies).await;
        let gitlab = provider("gitlab", "", &host.address, "t0ken").unwrap();
        let expected = Found { commit: COMMIT.into(), state, has_ci };
        assert_eq!(look(&*gitlab, "team/shop", "main").await, Ok(expected), "{:?}", host.asked());
    }
    let nobody = provider("gitlab", "", "http://127.0.0.1:1", "t0ken").unwrap();
    let error = decide(look(&*nobody, "team/shop", "main").await.map(Some), &DeployKind::Manual).unwrap_err();
    assert!(error.contains("cannot be reached") && !error.contains("t0ken"), "{error}");
}
