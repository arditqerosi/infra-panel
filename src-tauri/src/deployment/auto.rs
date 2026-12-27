//! Deploys a project when its branch has a new commit. The question goes to the server's own
//! clone, so it needs no account with the git host. It only runs while the app is open.

use crate::db::DbPool;
use crate::deployment::service::{self, DeployKind};
use crate::project::model::Project;
use crate::server::service as server_service;
use crate::ssh::shell_quote;
use std::collections::HashMap;
use std::time::Duration;
use tauri::AppHandle;

const EVERY: Duration = Duration::from_secs(60);

pub fn check_command(project: &Project) -> String {
    format!(
        "cd {} && git rev-parse HEAD && GIT_TERMINAL_PROMPT=0 git ls-remote origin {}",
        project.deploy_path,
        shell_quote(&format!("refs/heads/{}", project.branch))
    )
}

/// The branch's commit when the server does not have it yet.
pub fn new_commit(output: &str) -> Option<String> {
    let mut lines = output.lines().map(str::trim).filter(|line| !line.is_empty());
    let deployed = lines.next()?;
    let latest = lines.next()?.split_whitespace().next()?;
    (service::is_commit(deployed) && service::is_commit(latest) && deployed != latest).then(|| latest.to_string())
}

/// It failed before, maybe before the app was started again: trying it at every start would take
/// the site down for a moment each time.
async fn failed_before(pool: &DbPool, project_id: &str, commit: &str) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM deployments WHERE project_id = ? AND commit_hash = ? AND status = 'failed')")
        .bind(project_id)
        .bind(commit)
        .fetch_one(pool)
        .await
        .unwrap_or(false)
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    // A commit that failed to deploy is not tried again and again: only a newer one is.
    let mut tried: HashMap<String, String> = HashMap::new();
    loop {
        tokio::time::sleep(EVERY).await;
        let projects = sqlx::query_as::<_, Project>(
            "SELECT * FROM projects WHERE auto_deploy = 1 AND repo_url IS NOT NULL AND deployed_by <> 'ci'",
        )
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
        for project in projects {
            let Ok(server) = server_service::find(&pool, &project.server_id).await else { continue };
            let Ok(Ok(conn)) =
                tokio::time::timeout(Duration::from_secs(20), server_service::ssh_connect(&server)).await
            else {
                continue;
            };
            let Ok(Ok(output)) =
                tokio::time::timeout(Duration::from_secs(30), conn.execute(&check_command(&project))).await
            else {
                continue;
            };
            let Some(commit) = new_commit(&output) else { continue };
            if tried.get(&project.id) == Some(&commit) || failed_before(&pool, &project.id, &commit).await {
                continue;
            }
            // Also an error while its CI runs or after it failed: the next look asks again.
            if service::start(app.clone(), pool.clone(), &project.id, DeployKind::Auto(commit.clone())).await.is_ok() {
                tried.insert(project.id, commit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_failed_commit_is_remembered_after_a_restart() {
        let pool = crate::live_tests::pool().await;
        for sql in [
            "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')",
            "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's', 'shop', '/srv', '')",
            "INSERT INTO deployments (id, project_id, status, commit_hash, started_at) VALUES ('1', 'p', 'failed', 'bad', ''), ('2', 'p', 'success', 'good', '')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        assert!(failed_before(&pool, "p", "bad").await);
        assert!(!failed_before(&pool, "p", "good").await);
        assert!(!failed_before(&pool, "other", "bad").await);
    }

    #[test]
    fn only_a_different_commit_is_new() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        assert_eq!(new_commit(&format!("{a}\n{b}\trefs/heads/main\n")), Some(b.clone()));
        assert_eq!(new_commit(&format!("{a}\n{a}\trefs/heads/main\n")), None);
        // The branch was deleted, or git asked for a password.
        assert_eq!(new_commit(&format!("{a}\n")), None);
        assert_eq!(new_commit("fatal: not a git repository\nx\n"), None);
    }
}
