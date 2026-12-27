//! Tells when a CI run fails, for the projects that depend on CI: those it deploys, and those that
//! are only deployed when it passed. Only while the app runs.

use crate::ci::host::Failure;
use crate::ci::model::{CiState, Run};
use crate::db::DbPool;
use crate::git::commands::ask;
use crate::git::providers::host_and_path;
use crate::notify;
use crate::project::model::Project;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};
use tauri::AppHandle;

const EVERY: Duration = Duration::from_secs(60);
/// A host that refused or did not answer is left alone for a while.
const AFTER_TROUBLE: Duration = Duration::from_secs(5 * 60);

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ci_failures_told (
            source TEXT PRIMARY KEY,
            runs TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// A branch of a repository, and the projects that are deployed from it.
#[derive(Debug, PartialEq)]
struct Source {
    repo_url: String,
    branch: String,
    projects: Vec<String>,
}

/// Several environments of one app share a run: it is told once.
fn sources(projects: &[Project]) -> BTreeMap<String, Source> {
    let mut sources = BTreeMap::new();
    for project in projects {
        let Some(url) = &project.repo_url else { continue };
        let Some((host, path)) = host_and_path(url) else { continue };
        sources
            .entry(format!("{host}/{path}#{}", project.branch))
            .or_insert_with(|| Source { repo_url: url.clone(), branch: project.branch.clone(), projects: Vec::new() })
            .projects
            .push(project.name.clone());
    }
    sources
}

/// The failed runs to tell about, and those that count as told from now on. A run that was
/// repeated is told again when it fails again.
fn news(runs: &[Run], told: Option<&BTreeSet<String>>) -> (Vec<Run>, BTreeSet<String>) {
    let failed = || runs.iter().filter(|run| run.state == CiState::Failed && !run.stopped);
    // At the first look the failures are old news.
    let new = failed().filter(|run| told.is_some_and(|told| !told.contains(&run.id))).cloned().collect();
    (new, failed().map(|run| run.id.clone()).collect())
}

fn message(source: &Source, new: &[Run]) -> Option<(String, String)> {
    let newest = new.first()?;
    let what = if newest.title.is_empty() { newest.commit.chars().take(7).collect() } else { newest.title.clone() };
    let run = format!("{} #{} on {}: {what}", newest.name, newest.number, newest.branch);
    let body = if new.len() == 1 { run } else { format!("{} runs failed. The newest: {run}", new.len()) };
    Some((format!("{}: CI failed", source.projects.join(", ")), body))
}

async fn told(pool: &DbPool, source: &str) -> Result<Option<BTreeSet<String>>, String> {
    let saved: Option<String> = sqlx::query_scalar("SELECT runs FROM ci_failures_told WHERE source = ?")
        .bind(source)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(saved.map(|runs| runs.split_whitespace().map(str::to_string).collect()))
}

async fn save(pool: &DbPool, source: &str, runs: &BTreeSet<String>) -> Result<(), String> {
    let runs: Vec<&str> = runs.iter().map(String::as_str).collect();
    sqlx::query("INSERT INTO ci_failures_told (source, runs) VALUES (?, ?) ON CONFLICT(source) DO UPDATE SET runs = excluded.runs")
        .bind(source)
        .bind(runs.join(" "))
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// What to say about the runs of one source. Saved before it is said: told twice is worse than
/// not told when the disk is full.
async fn look(pool: &DbPool, name: &str, source: &Source, runs: &[Run]) -> Result<Option<(String, String)>, String> {
    let before = told(pool, name).await?;
    let (new, now) = news(runs, before.as_ref());
    if before.as_ref() != Some(&now) {
        save(pool, name, &now).await?;
    }
    Ok(message(source, &new))
}

/// A source that is not watched any more starts from the beginning when it is watched again.
async fn forget_others(pool: &DbPool, sources: &BTreeMap<String, Source>) {
    let known: Vec<String> = sqlx::query_scalar("SELECT source FROM ci_failures_told").fetch_all(pool).await.unwrap_or_default();
    for source in known.iter().filter(|source| !sources.contains_key(*source)) {
        let _ = sqlx::query("DELETE FROM ci_failures_told WHERE source = ?").bind(source).execute(pool).await;
    }
}

async fn runs(pool: &DbPool, source: &Source) -> Result<Option<Vec<Run>>, Failure> {
    let branch = source.branch.as_str();
    ask(pool, Some(&source.repo_url), |host, repo| async move { host.runs(&repo, Some(branch)).await }).await
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    let mut trouble: HashMap<String, Instant> = HashMap::new();
    loop {
        tokio::time::sleep(EVERY).await;
        let Ok(projects) = sqlx::query_as::<_, Project>(
            "SELECT * FROM projects WHERE repo_url IS NOT NULL AND (deployed_by = 'ci' OR only_when_ci_passed = 1) ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        else {
            continue;
        };
        let sources = sources(&projects);
        forget_others(&pool, &sources).await;
        for (name, source) in &sources {
            if trouble.get(name).is_some_and(|since| since.elapsed() < AFTER_TROUBLE) {
                continue;
            }
            match runs(&pool, source).await {
                Ok(Some(runs)) => {
                    trouble.remove(name);
                    if let Ok(Some((title, body))) = look(&pool, name, source, &runs).await {
                        notify::send(&app, &title, &body);
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    trouble.insert(name.clone(), Instant::now());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, state: CiState, stopped: bool) -> Run {
        Run {
            id: id.into(),
            name: "Tests".into(),
            number: id.into(),
            title: "Fix it".into(),
            commit: "abc".into(),
            branch: "main".into(),
            state,
            detail: String::new(),
            stopped,
            started_at: None,
            finished_at: None,
            url: String::new(),
            workflow: String::new(),
            can_rerun: false,
            can_cancel: false,
        }
    }

    #[tokio::test]
    async fn a_failure_is_told_once_and_old_ones_never() {
        let pool = crate::live_tests::pool().await;
        let source = Source { repo_url: String::new(), branch: "main".into(), projects: vec!["shop".into(), "shop-staging".into()] };
        let at = |runs: Vec<Run>| {
            let (pool, source) = (&pool, &source);
            async move { look(pool, "x", source, &runs).await.unwrap() }
        };
        let old = || run("1", CiState::Failed, false);
        assert_eq!(at(vec![old()]).await, None, "the first look");
        assert_eq!(at(vec![run("2", CiState::Running, false), old()]).await, None);
        let failed = || run("2", CiState::Failed, false);
        let told = at(vec![failed(), old()]).await;
        assert_eq!(told, Some(("shop, shop-staging: CI failed".into(), "Tests #2 on main: Fix it".into())));
        assert_eq!(at(vec![failed(), old()]).await, None, "also after a restart: it is in the database");
        assert_eq!(at(vec![run("3", CiState::Failed, true), failed(), old()]).await, None, "somebody cancelled it");
        // Repeated, and it failed again.
        assert_eq!(at(vec![run("2", CiState::Running, false), old()]).await, None);
        assert!(at(vec![failed(), old()]).await.is_some());
        // The app was closed for a while: one message, not three.
        let many = ["6", "5", "4"].map(|id| run(id, CiState::Failed, false)).to_vec();
        assert!(at(many).await.unwrap().1.starts_with("3 runs failed. The newest: Tests #6"));

        forget_others(&pool, &BTreeMap::new()).await;
        assert_eq!(at(vec![failed()]).await, None, "watched again after a pause");
    }

    #[tokio::test]
    async fn environments_of_one_branch_are_one_source() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')").execute(&pool).await.unwrap();
        for (id, url, branch) in [
            ("a", "git@github.com:me/shop.git", "main"),
            ("b", "https://github.com/me/shop", "main"),
            ("c", "https://github.com/me/shop", "staging"),
        ] {
            sqlx::query("INSERT INTO projects (id, server_id, name, repo_url, branch, deploy_path, created_at) VALUES (?, 's', ?, ?, ?, '/srv', '')")
                .bind(id)
                .bind(id)
                .bind(url)
                .bind(branch)
                .execute(&pool)
                .await
                .unwrap();
        }
        let projects: Vec<Project> = sqlx::query_as("SELECT * FROM projects ORDER BY id").fetch_all(&pool).await.unwrap();
        let sources = sources(&projects);
        assert_eq!(sources.len(), 2);
        assert_eq!(sources["github.com/me/shop#main"].projects, ["a", "b"]);
    }
}
