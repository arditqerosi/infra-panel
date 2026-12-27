use crate::backup::service::{self as backup, Busy, Reason};
use crate::ci::guard::{self, Checked};
use crate::db::DbPool;
use crate::deployment::{log, rebuild, rollout};
use crate::deployment::model::{Deployment, DeploymentStatus};
use crate::error::map_err;
use crate::notify;
use crate::project::env;
use crate::project::model::Project;
use crate::runtime::compose::{deploy_script, REPLACING};
use crate::secrets;
use crate::server::model::Server;
use crate::server::service::{self as server_service, ssh_connect, ssh_session_long_lived};
use crate::server::upkeep;
use crate::ssh::SshConnection;
use crate::tray;
use chrono::Utc;
use std::collections::BTreeMap;
use tauri::AppHandle;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub enum DeployKind {
    Manual,
    /// By hand as well, after a warning about CI.
    Anyway,
    /// Started by this new commit on the branch.
    Auto(String),
    /// At a time that was chosen before.
    Planned,
    /// Back to the code of this commit.
    Rollback(String),
    /// With base images that are downloaded and built on anew.
    Rebuild,
}

/// A full commit hash (SHA-1 or SHA-256).
pub fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// The commit that was checked, not the branch: a push may have come in between. `None` = the
/// newest one of the branch.
fn exact_commit<'a>(kind: &'a DeployKind, checked: Option<&'a Checked>) -> Option<&'a str> {
    match kind {
        DeployKind::Rollback(commit) => Some(commit),
        _ => checked.map(|checked| checked.commit.as_str()),
    }
}

/// Records a deploy and runs it in the background.
pub async fn start(app: AppHandle, pool: DbPool, project_id: &str, kind: DeployKind) -> Result<Deployment, String> {
    let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(project_id)
        .fetch_optional(&pool)
        .await
        .map_err(map_err)?
        .ok_or("Project not found")?;
    let server = server_service::find(&pool, &project.server_id).await?;

    let checked = guard::pass(&pool, &project, &kind).await?;
    if let DeployKind::Rollback(commit) = &kind {
        if project.repo_url.is_none() {
            return Err("Only a project with a git repository can be rolled back".to_string());
        }
        if !is_commit(commit) {
            return Err("Not a commit hash".to_string());
        }
        // Otherwise the next check would put the newer commit straight back.
        sqlx::query("UPDATE projects SET auto_deploy = 0 WHERE id = ?")
            .bind(project_id)
            .execute(&pool)
            .await
            .map_err(map_err)?;
    }

    let deployment = Deployment {
        id: Uuid::new_v4().to_string(),
        project_id: project_id.to_string(),
        status: DeploymentStatus::Running.as_str().to_string(),
        commit_hash: None,
        log: None,
        started_at: Utc::now().to_rfc3339(),
        finished_at: None,
    };
    // One statement, so two deploys of a project cannot both find it free.
    let inserted = sqlx::query(
        "INSERT INTO deployments (id, project_id, status, started_at) SELECT ?, ?, ?, ?
         WHERE NOT EXISTS (SELECT 1 FROM deployments WHERE project_id = ? AND status = 'running')",
    )
    .bind(&deployment.id)
    .bind(project_id)
    .bind(&deployment.status)
    .bind(&deployment.started_at)
    .bind(project_id)
    .execute(&pool)
    .await
    .map_err(map_err)?;
    if inserted.rows_affected() == 0 {
        return Err(format!("{} is already being deployed", project.name));
    }
    // After the deploy is recorded: a restore looks for a running deploy after it took its lock.
    let in_the_way = if backup::is_busy(project_id) {
        Some(format!("A backup or a restore of {} is running", project.name))
    } else {
        upkeep::doing(&server.id).map(str::to_string)
    };
    if let Some(why) = in_the_way {
        sqlx::query("DELETE FROM deployments WHERE id = ?")
            .bind(&deployment.id)
            .execute(&pool)
            .await
            .map_err(map_err)?;
        return Err(why);
    }

    let deployment_id = deployment.id.clone();
    tauri::async_runtime::spawn(async move {
        let rebuilt = (kind == DeployKind::Rebuild).then(|| (pool.clone(), deployment_id.clone(), project.clone()));
        run_deploy_task(app, pool, deployment_id, project, server, kind, checked).await;
        if let Some((pool, deployment_id, project)) = rebuilt {
            rebuild::record(&pool, &deployment_id, &project).await;
        }
    });
    Ok(deployment)
}

/// Puts the project's variables on the server, or removes the file when there are none.
/// Returns whether Compose must read it.
async fn send_variables(conn: &SshConnection, project: &Project) -> Result<bool, String> {
    // Without a keychain on this machine there cannot be any variables either.
    if !secrets::available() {
        return Ok(false);
    }
    write_variables(conn, project, &env::load(&project.id)?).await
}

pub async fn write_variables(
    conn: &SshConnection,
    project: &Project,
    variables: &BTreeMap<String, String>,
) -> Result<bool, String> {
    let file = env::ENV_FILE;
    if variables.is_empty() {
        conn.execute(&format!("cd {} && rm -f {file}", project.deploy_path))
            .await
            .map_err(|e| e.to_string())?;
        return Ok(false);
    }
    // Through stdin: on a command line every user of the server could read the values.
    let output = conn
        .execute_with_input(
            &format!(
                "cd {} && umask 077 && rm -f {file} && cat > {file}",
                project.deploy_path
            ),
            env::render(variables).as_bytes(),
        )
        .await
        .map_err(|e| e.to_string())?;
    if output.status != 0 {
        return Err(format!("Could not write {file}: {}", output.stderr.trim()));
    }
    Ok(true)
}

/// Returns the lines for the log.
async fn back_up(project: &Project, server: &Server) -> Result<Vec<String>, String> {
    let _busy = Busy::start(&project.id)?;
    // A connection of its own: a big database can be silent for longer than the deploy's allows.
    let session = ssh_session_long_lived(server).await?;
    let found = backup::dump_all(&session, project, Reason::BeforeDeploy).await?;
    if found.databases.is_empty() && found.not_covered.is_empty() {
        return Ok(vec!["No running database found: nothing was backed up.".to_string()]);
    }
    let done = found.databases.iter().map(|d| format!("Backed up {} ({}).", d.name, d.service));
    Ok(done.chain(found.not_covered.iter().map(|what| format!("Not backed up. {what}"))).collect())
}

async fn run_deploy_task(
    app: AppHandle,
    pool: DbPool,
    deployment_id: String,
    project: Project,
    server: Server,
    kind: DeployKind,
    checked: Option<Checked>,
) {
    let title = |success: bool| match (&kind, success) {
        (DeployKind::Rollback(_), true) => format!("{} rolled back", project.name),
        (DeployKind::Rollback(_), false) => format!("{}: rollback failed", project.name),
        (DeployKind::Rebuild, true) => format!("{} rebuilt", project.name),
        (DeployKind::Rebuild, false) => format!("{}: rebuild failed", project.name),
        (_, true) => format!("{} deployed", project.name),
        (_, false) => format!("{}: deploy failed", project.name),
    };
    tray::refresh(&app).await;
    let conn = match ssh_connect(&server).await {
        Ok(conn) => conn,
        Err(e) => {
            let msg = format!("SSH connection failed: {}", e);
            finalize_deploy(&pool, &deployment_id, false, &msg, None).await;
            log::emit(&app, &deployment_id, &msg, true, false);
            notify::send(&app, &title(false), &msg);
            tray::refresh(&app).await;
            return;
        }
    };

    let mut log_lines = vec![match &kind {
        DeployKind::Manual => "Connected. Starting deployment...".to_string(),
        DeployKind::Anyway => "Connected. Starting deployment, whatever CI says...".to_string(),
        DeployKind::Auto(_) => "Connected. Starting deployment of a new commit...".to_string(),
        DeployKind::Planned => "Connected. Starting the planned deployment...".to_string(),
        DeployKind::Rollback(commit) => format!("Connected. Rolling back to {commit}..."),
        DeployKind::Rebuild => "Connected. Rebuilding with fresh images...".to_string(),
    }];
    log::emit(&app, &deployment_id, &log_lines[0], false, false);

    let commit = exact_commit(&kind, checked.as_ref());
    if let Some(checked) = &checked {
        log::emit(&app, &deployment_id, &checked.note, false, false);
        log_lines.push(checked.note.clone());
    }
    let backed_up = if project.backup_before_deploy {
        log::emit(&app, &deployment_id, "Backing up the databases...", false, false);
        back_up(&project, &server).await
    } else {
        Ok(Vec::new())
    };
    let prepared = match backed_up {
        Ok(lines) => {
            for line in lines {
                log::emit(&app, &deployment_id, &line, false, false);
                log_lines.push(line);
            }
            match rollout::keep_variables(&conn, &project).await {
                Ok(()) => send_variables(&conn, &project).await,
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(format!("nothing was deployed, because the backup before it failed. {e}")),
    };
    let mut say = |line: String| {
        log::emit(&app, &deployment_id, &line, false, false);
        log_lines.push(line);
    };
    let mut deployed = None;
    let result = match prepared {
        Ok(has_variables) if kind == DeployKind::Rebuild => {
            rebuild::roll_out(&conn, &project, commit, has_variables, &mut deployed, &mut say).await
        }
        Ok(has_variables) => roll_out(&conn, &project, commit, has_variables, &mut deployed, &mut say).await,
        Err(e) => Err(e),
    };
    let success = result.is_ok();
    if let Err(e) = &result {
        say(format!("Deploy failed: {e}"));
    }

    finalize_deploy(&pool, &deployment_id, success, &log_lines.join("\n"), deployed.as_deref()).await;
    let final_msg = if success { "Deployment complete." } else { "Deployment failed." };
    log::emit(&app, &deployment_id, final_msg, true, success);
    notify::send(&app, &title(success), &format!("on {}", server.name));
    tray::refresh(&app).await;
}

async fn head(conn: &SshConnection, project: &Project) -> Option<String> {
    conn.execute(&format!("cd {} && git rev-parse HEAD", project.deploy_path))
        .await
        .ok()
        .map(|hash| hash.trim().to_string())
        .filter(|hash| is_commit(hash))
}

/// Builds, replaces the containers, waits until they are up, and puts the old version back when
/// one of these fails. `deployed` becomes the commit this was about.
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
    let result = run_script(conn, project, &deploy_script(project, commit, has_variables), has_variables, &before, deployed, say).await;
    rollout::drop_images(conn, project, &before).await;
    result
}

/// `roll_out` with another script. It must print `REPLACING` before it touches the containers.
pub(crate) async fn run_script(
    conn: &SshConnection,
    project: &Project,
    script: &str,
    has_variables: bool,
    before: &rollout::Before,
    deployed: &mut Option<String>,
    say: &mut (dyn FnMut(String) + Send),
) -> Result<(), String> {
    let mut replacing = false;
    let ran = conn
        .execute_streaming(script, |chunk| {
            for line in chunk.lines().filter(|line| !line.is_empty()) {
                replacing |= line.contains(REPLACING);
                say(line.to_string());
            }
        })
        .await
        .map_err(|e| e.to_string());
    *deployed = head(conn, project).await;
    let result = match ran {
        Ok(()) => {
            say("Waiting until the containers are up...".to_string());
            rollout::wait_until_up(conn, project, has_variables, before).await
        }
        Err(e) => Err(e),
    };
    let Err(why) = result else {
        rollout::drop_variables(conn, project).await;
        return after_deploy(conn, project, say).await;
    };

    // The commands may still run on the server when only the connection ended. Two at once would
    // leave a mix of both versions.
    if conn.execute("true").await.is_err() {
        return Err(format!("{why}. The connection to the server was lost: check what runs there."));
    }
    if replacing {
        for line in rollout::last_words(conn, project, has_variables).await {
            say(line);
        }
        if before.is_first() {
            return Err(format!("{why}. There is no earlier version to go back to."));
        }
        say(format!("{why}. Putting the old version back..."));
    }
    match rollout::restore(conn, project, has_variables, before, replacing).await {
        Err(e) => return Err(format!("{why}. The old version could not be put back: {e}")),
        Ok(()) if !replacing => return Err(format!("{why}. The running containers were not touched.")),
        Ok(()) => {}
    }
    match rollout::wait_until_up(conn, project, has_variables, before).await {
        Ok(()) => Err(format!("{why}. The old version runs again.")),
        Err(e) => Err(format!("{why}. The old version was put back, but {e}")),
    }
}

/// Its failure marks the deploy as failed, but the new version is up and stays.
async fn after_deploy(conn: &SshConnection, project: &Project, say: &mut (dyn FnMut(String) + Send)) -> Result<(), String> {
    let Some(command) = project.post_deploy.as_deref().filter(|c| !c.trim().is_empty()) else { return Ok(()) };
    conn.execute_streaming(&format!("cd {} && {command}", project.deploy_path), |chunk| {
        for line in chunk.lines().filter(|line| !line.is_empty()) {
            say(line.to_string());
        }
    })
    .await
    .map_err(|e| format!("The new version is up, but the post-deploy command failed: {e}"))
}

async fn finalize_deploy(pool: &DbPool, deployment_id: &str, success: bool, log: &str, commit: Option<&str>) {
    let status = if success {
        DeploymentStatus::Success
    } else {
        DeploymentStatus::Failed
    };
    let _ = sqlx::query("UPDATE deployments SET status = ?, log = ?, finished_at = ?, commit_hash = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(log)
        .bind(Utc::now().to_rfc3339())
        .bind(commit)
        .bind(deployment_id)
        .execute(pool)
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checked_commit_is_deployed_and_not_the_branch() {
        let checked = Checked { commit: "a".repeat(40), note: String::new() };
        assert_eq!(exact_commit(&DeployKind::Manual, Some(&checked)), Some(checked.commit.as_str()));
        assert_eq!(exact_commit(&DeployKind::Auto("b".repeat(40)), Some(&checked)), Some(checked.commit.as_str()));
        assert_eq!(exact_commit(&DeployKind::Rollback("old".into()), None), Some("old"));
        assert_eq!(exact_commit(&DeployKind::Planned, None), None);
    }
}
