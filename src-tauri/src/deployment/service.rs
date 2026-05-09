use crate::db::DbPool;
use crate::deployment::log;
use crate::deployment::model::DeploymentStatus;
use crate::project::model::Project;
use crate::server::model::Server;
use crate::server::service::ssh_connect;
use chrono::Utc;
use tauri::AppHandle;

pub async fn run_deploy_task(
    app: AppHandle,
    pool: DbPool,
    deployment_id: String,
    project: Project,
    server: Server,
) {
    let conn_result = ssh_connect(&server).await;
    let conn = match conn_result {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("SSH connection failed: {}", e);
            log::emit(&app, &deployment_id, &msg, true, false);
            finalize_deploy(&pool, &deployment_id, false, &msg).await;
            return;
        }
    };

    log::emit(&app, &deployment_id, "Connected. Starting deployment...", false, false);

    let deploy_script = build_deploy_script(&project);
    let mut log_lines: Vec<String> = vec!["Connected. Starting deployment...".to_string()];

    let app_clone = app.clone();
    let dep_id_clone = deployment_id.clone();
    let mut log_lines_clone = Vec::new();

    let result = conn
        .execute_streaming(&deploy_script, |chunk| {
            for line in chunk.lines() {
                if !line.is_empty() {
                    log_lines_clone.push(line.to_string());
                    log::emit(&app_clone, &dep_id_clone, line, false, false);
                }
            }
        })
        .await;

    log_lines.extend(log_lines_clone);
    let success = result.is_ok();

    if let Err(ref e) = result {
        let err_line = format!("Deploy failed: {}", e);
        log_lines.push(err_line.clone());
        log::emit(&app, &deployment_id, &err_line, false, false);
    }

    let final_msg = if success {
        "Deployment complete."
    } else {
        "Deployment failed."
    };
    log::emit(&app, &deployment_id, final_msg, true, success);
    finalize_deploy(&pool, &deployment_id, success, &log_lines.join("\n")).await;
}

pub async fn finalize_deploy(pool: &DbPool, deployment_id: &str, success: bool, log: &str) {
    let finished_at = Utc::now().to_rfc3339();
    let status = if success {
        DeploymentStatus::Success
    } else {
        DeploymentStatus::Failed
    };
    let _ = sqlx::query(
        "UPDATE deployments SET status = ?, log = ?, finished_at = ? WHERE id = ?",
    )
    .bind(status.as_str())
    .bind(log)
    .bind(&finished_at)
    .bind(deployment_id)
    .execute(pool)
    .await;
}

pub fn build_deploy_script(project: &Project) -> String {
    let mut script = String::new();
    script.push_str(&format!("cd {} && ", project.deploy_path));
    if let Some(ref pre) = project.pre_deploy {
        script.push_str(&format!("{} && ", pre));
    }
    if project.repo_url.is_some() {
        script.push_str(&format!(
            "git fetch origin && \\\ngit reset --hard origin/{} && ",
            project.branch
        ));
    }
    script.push_str(&format!(
        "docker compose -f {} pull && \\\ndocker compose -f {} down && \\\ndocker compose -f {} up -d --build",
        project.compose_file, project.compose_file, project.compose_file
    ));
    if let Some(ref post) = project.post_deploy {
        script.push_str(&format!(" && {}", post));
    }
    script
}
