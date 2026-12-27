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
#[path = "../../tests/unit/ci/guard.rs"]
mod tests;
