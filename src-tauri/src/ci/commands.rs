use crate::audit;
use crate::ci::guard;
use crate::ci::host::Answer;
use crate::ci::log::Log;
use crate::ci::model::{CiState, Job, JobAction, Run, Workflow};
use crate::db::DbPool;
use crate::deployment::service::{is_commit, DeployKind};
use crate::error::CmdResult;
use crate::git::commands::ask;
use crate::git::providers::GitProvider;
use crate::project::model::Project;
use crate::project::repository::find;
use futures::{stream, StreamExt, TryStreamExt};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use tauri::State;

/// Each one is up to three questions to the host.
const COMMITS: usize = 20;
const AT_ONCE: usize = 4;

/// A run, job or workflow as the hosts number them; it becomes part of an address.
fn check_id(id: &str) -> Result<(), String> {
    let good = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '{' | '}'));
    good.then_some(()).ok_or_else(|| "Not a run or a job".to_string())
}

/// Asks the project's host, and calls it an error when no account is on it.
async fn ask_for<T, F, Fut>(pool: &DbPool, project: &Project, call: F) -> Result<T, String>
where
    F: Fn(Arc<dyn GitProvider>, String) -> Fut,
    Fut: Future<Output = Answer<T>>,
{
    ask(pool, project.repo_url.as_deref(), call)
        .await
        .map_err(|e| e.text)?
        .ok_or_else(|| "There is no git account for this repository's host. Add one under Git accounts.".to_string())
}

/// The CI of the given commits, the first 20 of them. Empty without a git account.
#[tauri::command]
pub async fn ci_states(pool: State<'_, DbPool>, project_id: String, commits: Vec<String>) -> CmdResult<BTreeMap<String, CiState>> {
    let project = find(pool.inner(), &project_id).await?;
    let commits: Vec<String> = commits.into_iter().filter(|commit| is_commit(commit)).take(COMMITS).collect();
    let commits = commits.as_slice();
    let states = ask(pool.inner(), project.repo_url.as_deref(), |host, repo| async move {
        stream::iter(commits.to_vec())
            .map(|commit| {
                let (host, repo) = (host.clone(), repo.clone());
                async move { host.commit_status(&repo, &commit, None).await.map(|state| (commit, state)) }
            })
            .buffered(AT_ONCE)
            .try_collect()
            .await
    })
    .await
    .map_err(|e| e.text)?;
    Ok(states.unwrap_or_default())
}

/// What holds back a deploy by hand. `None` = nothing.
#[tauri::command]
pub async fn ci_guard(pool: State<'_, DbPool>, project_id: String) -> CmdResult<Option<String>> {
    let project = find(pool.inner(), &project_id).await?;
    Ok(guard::pass(pool.inner(), &project, &DeployKind::Manual).await.err())
}

/// The newest runs, of the project's branch or of all.
#[tauri::command]
pub async fn list_ci_runs(pool: State<'_, DbPool>, project_id: String, all_branches: bool) -> CmdResult<Vec<Run>> {
    let project = find(pool.inner(), &project_id).await?;
    let branch = (!all_branches).then_some(project.branch.as_str());
    ask_for(pool.inner(), &project, |host, repo| async move { host.runs(&repo, branch).await }).await
}

#[tauri::command]
pub async fn list_ci_jobs(pool: State<'_, DbPool>, project_id: String, run_id: String) -> CmdResult<Vec<Job>> {
    check_id(&run_id)?;
    let project = find(pool.inner(), &project_id).await?;
    let run = run_id.as_str();
    ask_for(pool.inner(), &project, |host, repo| async move { host.jobs(&repo, run).await }).await
}

#[tauri::command]
pub async fn ci_job_log(pool: State<'_, DbPool>, project_id: String, run_id: String, job_id: String) -> CmdResult<Log> {
    check_id(&run_id)?;
    check_id(&job_id)?;
    let project = find(pool.inner(), &project_id).await?;
    let (run, job) = (run_id.as_str(), job_id.as_str());
    ask_for(pool.inner(), &project, |host, repo| async move { host.job_log(&repo, run, job).await }).await
}

/// What can be started by itself. Empty: the host starts the whole pipeline.
#[tauri::command]
pub async fn list_ci_workflows(pool: State<'_, DbPool>, project_id: String) -> CmdResult<Vec<Workflow>> {
    let project = find(pool.inner(), &project_id).await?;
    ask_for(pool.inner(), &project, |host, repo| async move { host.workflows(&repo).await }).await
}

async fn note(pool: &DbPool, project: &Project, action: &str, detail: String, result: &Result<(), String>) {
    audit::record(pool, "server", &project.server_id, action, &project.name, Some(detail), result).await;
}

#[tauri::command]
pub async fn start_ci_run(pool: State<'_, DbPool>, project_id: String, workflow_id: Option<String>) -> CmdResult<()> {
    if let Some(id) = &workflow_id {
        check_id(id)?;
    }
    let project = find(pool.inner(), &project_id).await?;
    let (branch, workflow) = (project.branch.as_str(), workflow_id.as_deref());
    let result = ask_for(pool.inner(), &project, |host, repo| async move { host.start(&repo, branch, workflow).await }).await;
    let of = workflow.map(|id| format!(" workflow={id}")).unwrap_or_default();
    note(pool.inner(), &project, "start-ci", format!("branch={branch}{of}"), &result).await;
    result
}

#[tauri::command]
pub async fn rerun_ci_run(pool: State<'_, DbPool>, project_id: String, run_id: String) -> CmdResult<()> {
    check_id(&run_id)?;
    let project = find(pool.inner(), &project_id).await?;
    let run = run_id.as_str();
    let result = ask_for(pool.inner(), &project, |host, repo| async move { host.rerun(&repo, run).await }).await;
    note(pool.inner(), &project, "rerun-ci", format!("run={run}"), &result).await;
    result
}

#[tauri::command]
pub async fn cancel_ci_run(pool: State<'_, DbPool>, project_id: String, run_id: String) -> CmdResult<()> {
    check_id(&run_id)?;
    let project = find(pool.inner(), &project_id).await?;
    let run = run_id.as_str();
    let result = ask_for(pool.inner(), &project, |host, repo| async move { host.cancel(&repo, run).await }).await;
    note(pool.inner(), &project, "cancel-ci", format!("run={run}"), &result).await;
    result
}

/// Repeats one job, or starts one that waits for a person.
#[tauri::command]
pub async fn run_ci_job(pool: State<'_, DbPool>, project_id: String, run_id: String, job_id: String, action: JobAction) -> CmdResult<()> {
    check_id(&run_id)?;
    check_id(&job_id)?;
    let project = find(pool.inner(), &project_id).await?;
    let (run, job) = (run_id.as_str(), job_id.as_str());
    let result = ask_for(pool.inner(), &project, |host, repo| async move { host.run_job(&repo, run, job, action).await }).await;
    let name = match action {
        JobAction::Rerun => "rerun-ci-job",
        JobAction::Start => "start-ci-job",
    };
    note(pool.inner(), &project, name, format!("run={run} job={job}"), &result).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_cannot_lead_somewhere_else() {
        assert!(check_id("123").is_ok() && check_id("{17ac964b-b6b2}").is_ok());
        for bad in ["", "..", "1/../2", "1?x=y", "1#"] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
    }
}
