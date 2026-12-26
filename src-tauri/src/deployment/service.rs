use crate::backup::service::{self as backup, Busy, Reason};
use crate::db::DbPool;
use crate::deployment::log;
use crate::deployment::model::{Deployment, DeploymentStatus};
use crate::error::map_err;
use crate::notify;
use crate::project::env;
use crate::project::model::Project;
use crate::runtime::compose::deploy_script;
use crate::secrets;
use crate::server::model::Server;
use crate::server::service::{self as server_service, ssh_connect, ssh_session_long_lived};
use crate::ssh::SshConnection;
use crate::tray;
use chrono::Utc;
use std::collections::BTreeMap;
use tauri::AppHandle;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub enum DeployKind {
    Manual,
    /// Started by a new commit on the branch.
    Auto,
    /// Back to the code of this commit.
    Rollback(String),
}

/// A full commit hash (SHA-1 or SHA-256).
pub fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.chars().all(|c| c.is_ascii_hexdigit())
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
    if backup::is_busy(project_id) {
        sqlx::query("DELETE FROM deployments WHERE id = ?")
            .bind(&deployment.id)
            .execute(&pool)
            .await
            .map_err(map_err)?;
        return Err(format!("A backup or a restore of {} is running", project.name));
    }

    let deployment_id = deployment.id.clone();
    tauri::async_runtime::spawn(async move {
        run_deploy_task(app, pool, deployment_id, project, server, kind).await;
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
    let databases = backup::dump_all(&session, project, Reason::BeforeDeploy).await?;
    if databases.is_empty() {
        return Ok(vec!["No running database found: nothing was backed up.".to_string()]);
    }
    Ok(databases.iter().map(|d| format!("Backed up {} ({}).", d.name, d.service)).collect())
}

async fn run_deploy_task(
    app: AppHandle,
    pool: DbPool,
    deployment_id: String,
    project: Project,
    server: Server,
    kind: DeployKind,
) {
    let title = |success: bool| match (&kind, success) {
        (DeployKind::Rollback(_), true) => format!("{} rolled back", project.name),
        (DeployKind::Rollback(_), false) => format!("{}: rollback failed", project.name),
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
        DeployKind::Auto => "Connected. Starting deployment of a new commit...".to_string(),
        DeployKind::Rollback(commit) => format!("Connected. Rolling back to {commit}..."),
    }];
    log::emit(&app, &deployment_id, &log_lines[0], false, false);

    let commit = match &kind {
        DeployKind::Rollback(commit) => Some(commit.as_str()),
        _ => None,
    };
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
            send_variables(&conn, &project).await
        }
        Err(e) => Err(format!("nothing was deployed, because the backup before it failed. {e}")),
    };
    let result = match prepared {
        Ok(has_variables) => conn
            .execute_streaming(&deploy_script(&project, commit, has_variables), |chunk| {
                for line in chunk.lines() {
                    if !line.is_empty() {
                        log_lines.push(line.to_string());
                        log::emit(&app, &deployment_id, line, false, false);
                    }
                }
            })
            .await
            .map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    let success = result.is_ok();

    if let Err(e) = &result {
        let line = format!("Deploy failed: {}", e);
        log::emit(&app, &deployment_id, &line, false, false);
        log_lines.push(line);
    }
    let deployed = conn
        .execute(&format!("cd {} && git rev-parse HEAD", project.deploy_path))
        .await
        .ok()
        .map(|hash| hash.trim().to_string())
        .filter(|hash| is_commit(hash));

    finalize_deploy(&pool, &deployment_id, success, &log_lines.join("\n"), deployed.as_deref()).await;
    let final_msg = if success { "Deployment complete." } else { "Deployment failed." };
    log::emit(&app, &deployment_id, final_msg, true, success);
    notify::send(&app, &title(success), &format!("on {}", server.name));
    tray::refresh(&app).await;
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
