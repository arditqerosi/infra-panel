//! Keeps a deploy back until the CI of its commit passed, for projects that want it.

use crate::ci::host::{Answer, Failure};
use crate::ci::model::CiState;
use crate::db::DbPool;
use crate::deployment::service::{is_commit, DeployKind};
use crate::git::commands::ask;
use crate::git::providers::GitProvider;
use crate::project::model::{Project, BY_CI};

/// What the host says about the newest commit of a branch.
#[derive(Debug, PartialEq)]
pub struct Found {
    commit: String,
    state: CiState,
    /// Whether the repository has any CI. Only asked when none ran for the commit.
    has_ci: bool,
}

/// This commit, and no other, may be deployed.
#[derive(Debug, PartialEq)]
pub struct Checked {
    pub commit: String,
    /// For the deploy's log.
    pub note: String,
}

/// Whether CI must be asked. The error: this app does not deploy the project at all.
fn is_asked(project: &Project, kind: &DeployKind) -> Result<bool, String> {
    if project.deployed_by == BY_CI {
        return Err(format!("CI deploys {}. Start or repeat its run instead.", project.name));
    }
    let skips = matches!(kind, DeployKind::Rollback(_) | DeployKind::Anyway);
    Ok(project.only_when_ci_passed && project.repo_url.is_some() && !skips)
}

fn decide(found: Answer<Option<Found>>, kind: &DeployKind) -> Result<Checked, String> {
    let found = match found {
        Ok(Some(found)) => found,
        Ok(None) => {
            return Err("CI cannot be checked: there is no git account for this repository's host. Add one under Git accounts.".to_string())
        }
        Err(e) => return Err(format!("CI cannot be checked. {}", e.text)),
    };
    // It becomes part of a command on the server.
    if !is_commit(&found.commit) {
        return Err("CI cannot be checked: the git host did not name the newest commit.".to_string());
    }
    // The host may be a moment behind. Deploying its older commit would count for the new one.
    if matches!(kind, DeployKind::Auto(new) if *new != found.commit) {
        return Err("The git host does not name the new commit yet.".to_string());
    }
    let short = &found.commit[..7];
    let note = match (found.state, found.has_ci) {
        (CiState::Passed, _) => format!("CI passed for {short}."),
        (CiState::None, false) => format!("The repository has no CI, so {short} is deployed without a check."),
        (CiState::Running, _) => return Err(format!("CI still runs for {short}, or waits for a person.")),
        (CiState::Failed, _) => return Err(format!("CI did not pass for {short}.")),
        (CiState::None, true) => return Err(format!("CI did not run for {short} yet.")),
    };
    Ok(Checked { commit: found.commit, note })
}

async fn look(host: &dyn GitProvider, repo: &str, branch: &str) -> Answer<Found> {
    let commit = host.latest_commit(repo, branch).await.map_err(Failure::refusal)?.hash;
    let state = host.commit_status(repo, &commit, Some(branch)).await?;
    let has_ci = state != CiState::None || host.has_ci(repo, &commit).await?;
    Ok(Found { commit, state, has_ci })
}

/// The commit to deploy, or `None` for the newest one of the branch. The error says what holds the
/// deploy back.
pub async fn pass(pool: &DbPool, project: &Project, kind: &DeployKind) -> Result<Option<Checked>, String> {
    if !is_asked(project, kind)? {
        return Ok(None);
    }
    let branch = project.branch.as_str();
    let found = ask(pool, project.repo_url.as_deref(), |host, repo| async move { look(&*host, &repo, branch).await }).await;
    decide(found, kind).map(Some)
}

#[cfg(test)]
mod tests {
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
}
