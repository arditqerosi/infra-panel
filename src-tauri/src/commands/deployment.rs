use crate::db::DbPool;
use crate::models::{Deployment, DeploymentStatus, Project, Server};
use crate::ssh::SshConnection;
use chrono::Utc;
use tauri::State;
use uuid::Uuid;

use super::{map_err, CmdResult};

#[tauri::command]
pub async fn list_deployments(
    pool: State<'_, DbPool>,
    project_id: String,
) -> CmdResult<Vec<Deployment>> {
    sqlx::query_as::<_, Deployment>(
        "SELECT * FROM deployments WHERE project_id = ? ORDER BY started_at DESC LIMIT 50",
    )
    .bind(&project_id)
    .fetch_all(pool.inner())
    .await
    .map_err(map_err)
}

#[tauri::command]
pub async fn trigger_deploy(pool: State<'_, DbPool>, project_id: String) -> CmdResult<Deployment> {
    let project = sqlx::query_as::<_, Project>("SELECT * FROM projects WHERE id = ?")
        .bind(&project_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Project not found".to_string())?;

    let server = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE id = ?")
        .bind(&project.server_id)
        .fetch_optional(pool.inner())
        .await
        .map_err(map_err)?
        .ok_or_else(|| "Server not found".to_string())?;

    let deployment_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO deployments (id, project_id, status, started_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&deployment_id)
    .bind(&project_id)
    .bind(DeploymentStatus::Running.as_str())
    .bind(&now)
    .execute(pool.inner())
    .await
    .map_err(map_err)?;

    let conn = match server.auth_type.as_str() {
        "password" => {
            let password = server.password_encrypted.ok_or("Password not found")?;
            let password = String::from_utf8(password).map_err(map_err)?;
            SshConnection::connect_with_password(
                &server.host,
                server.port as u16,
                &server.username,
                &password,
            )
            .await
            .map_err(map_err)?
        }
        _ => {
            let ssh_key = server.ssh_key_encrypted.ok_or("SSH key not found")?;
            let ssh_key = String::from_utf8(ssh_key).map_err(map_err)?;
            SshConnection::connect_with_key(
                &server.host,
                server.port as u16,
                &server.username,
                &ssh_key,
            )
            .await
            .map_err(map_err)?
        }
    };

    let deploy_script = build_deploy_script(&project);
    let result = conn.execute(&deploy_script).await;

    let finished_at = Utc::now().to_rfc3339();
    let (status, log) = match result {
        Ok(output) => (DeploymentStatus::Success, output),
        Err(e) => (DeploymentStatus::Failed, e.to_string()),
    };

    sqlx::query("UPDATE deployments SET status = ?, log = ?, finished_at = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(&log)
        .bind(&finished_at)
        .bind(&deployment_id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;

    Ok(Deployment {
        id: deployment_id,
        project_id,
        status: status.as_str().to_string(),
        commit_hash: None,
        log: Some(log),
        started_at: now,
        finished_at: Some(finished_at),
    })
}

fn build_deploy_script(project: &Project) -> String {
    let mut script = String::new();

    script.push_str(&format!("cd {} && ", project.deploy_path));

    if let Some(ref pre) = project.pre_deploy {
        script.push_str(&format!("{} && ", pre));
    }

    if let Some(ref _repo_url) = project.repo_url {
        script.push_str(&format!(
            r#"git fetch origin && \
git reset --hard origin/{} && "#,
            project.branch
        ));
    }

    script.push_str(&format!(
        r#"docker compose -f {} pull && \
docker compose -f {} down && \
docker compose -f {} up -d --build"#,
        project.compose_file, project.compose_file, project.compose_file
    ));

    if let Some(ref post) = project.post_deploy {
        script.push_str(&format!(" && {}", post));
    }

    script
}
