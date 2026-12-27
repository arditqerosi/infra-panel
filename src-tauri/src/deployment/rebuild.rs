//! A deploy that builds the images anew. A normal one reuses the layers that Docker kept, so the
//! security fixes in a base image never reach the project.

use crate::audit;
use crate::db::DbPool;
use crate::deployment::model::Deployment;
use crate::deployment::rollout;
use crate::deployment::service::{self, DeployKind};
use crate::error::CmdResult;
use crate::project::model::Project;
use crate::runtime::compose::rebuild_script;
use crate::ssh::{shell_quote, SshConnection};
use std::collections::BTreeSet;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn rebuild_project(app: AppHandle, pool: State<'_, DbPool>, project_id: String) -> CmdResult<Deployment> {
    service::start(app, pool.inner().clone(), &project_id, DeployKind::Rebuild).await
}

/// Like a normal deploy, with the way back.
pub(crate) async fn roll_out(
    conn: &SshConnection,
    project: &Project,
    commit: Option<&str>,
    has_variables: bool,
    deployed: &mut Option<String>,
    say: &mut (dyn FnMut(String) + Send),
) -> Result<(), String> {
    let before = rollout::look_before(conn, project, has_variables).await?;
    rollout::keep_images(conn, project, &before).await;
    let mut bases = BTreeSet::new();
    let mut listen = |line: String| {
        bases.extend(base_image(&line).map(str::to_string));
        say(line);
    };
    let result = service::run_script(conn, project, &rebuild_script(project, commit, has_variables), has_variables, &before, deployed, &mut listen).await;
    rollout::drop_images(conn, project, &before).await;
    if result.is_ok() {
        for image in bases {
            refresh(conn, &image, say).await;
        }
    }
    result
}

/// The image in a line of the build like `#3 [internal] load metadata for docker.io/library/alpine:3`.
fn base_image(line: &str) -> Option<&str> {
    let image = line.split_once("load metadata for ")?.1.trim().trim_end_matches(':');
    image.starts_with(|c: char| c.is_ascii_alphanumeric()).then_some(image)
}

/// `build --pull` leaves the server's own copy of a base image as it was, and the next normal
/// deploy would build on that old copy again.
async fn refresh(conn: &SshConnection, image: &str, say: &mut (dyn FnMut(String) + Send)) {
    let image = shell_quote(image);
    let command = format!("! docker image inspect {image} >/dev/null 2>&1 || docker pull -q {image}");
    if !conn.execute_full(&command).await.is_ok_and(|output| output.status == 0) {
        say(format!("The server's copy of {image} could not be renewed: the next normal deploy may build on the old one."));
    }
}

/// Puts a rebuild that ended into the audit log, with the last line of its own log as the reason
/// when it failed.
pub(super) async fn record(pool: &DbPool, deployment_id: &str, project: &Project) {
    let ended: Option<(String, Option<String>)> = sqlx::query_as("SELECT status, log FROM deployments WHERE id = ?")
        .bind(deployment_id)
        .fetch_optional(pool)
        .await
        .unwrap_or_default();
    // The project was deleted meanwhile, and its history with it.
    let Some((status, log)) = ended else { return };
    let result = if status == "success" { Ok(()) } else { Err(log.unwrap_or_default().lines().last().unwrap_or_default().to_string()) };
    audit::record(pool, "server", &project.server_id, "rebuild", &project.name, None, &result).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_base_images_in_the_log() {
        assert_eq!(base_image("#3 [internal] load metadata for docker.io/library/alpine:3.20"), Some("docker.io/library/alpine:3.20"));
        assert_eq!(base_image("#3 load metadata for --help"), None);
        assert_eq!(base_image("#5 [1/2] FROM docker.io/library/alpine:3.20"), None);
    }

    #[tokio::test]
    async fn the_audit_log_gets_the_result() {
        let pool = crate::live_tests::pool().await;
        for sql in [
            "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', '')",
            "INSERT INTO projects (id, server_id, name, deploy_path, created_at) VALUES ('p', 's', 'shop', '/srv', '')",
            "INSERT INTO deployments (id, project_id, status, log, started_at) VALUES ('1', 'p', 'failed', 'one\ntwo', ''), ('2', 'p', 'success', 'x', '')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let project: Project = sqlx::query_as("SELECT * FROM projects").fetch_one(&pool).await.unwrap();
        for id in ["1", "2", "gone"] {
            record(&pool, id, &project).await;
        }
        let rows: Vec<(String, String, bool, Option<String>)> =
            sqlx::query_as("SELECT action, target, ok, error FROM audit_log ORDER BY ok").fetch_all(&pool).await.unwrap();
        let row = |ok: bool, error: Option<&str>| ("rebuild".to_string(), "shop".to_string(), ok, error.map(str::to_string));
        assert_eq!(rows, [row(false, Some("two")), row(true, None)]);
    }
}
