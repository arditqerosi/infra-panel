//! The shell scripts that deploy a project.

use crate::project::model::Project;

/// Printed by the deploy script between building and replacing: before it, the old containers were
/// not touched.
pub const REPLACING: &str = "Built. Replacing the containers...";

/// `docker compose` for a project, to be run in its folder. `panel_env` makes Compose read the
/// variables kept in this app as well.
pub fn compose_command(project: &Project, panel_env: bool) -> String {
    if !panel_env {
        return format!("docker compose -f {}", project.compose_file);
    }
    // Naming any file turns off the default `.env` beside the Compose file, so it is named too.
    let default_env = match project.compose_file.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/.env"),
        None => ".env".to_string(),
    };
    format!(
        "docker compose $([ -f {default_env} ] && echo \"--env-file {default_env}\") --env-file {} -f {}",
        crate::project::env::ENV_FILE, project.compose_file
    )
}

/// The command a Compose project is deployed with. `commit` deploys that commit instead of the
/// branch.
///
/// The old containers run until the new images are built. All of them are then recreated, also the
/// unchanged ones: code that is mounted from the folder is only read again by a new process.
pub fn deploy_script(project: &Project, commit: Option<&str>, panel_env: bool) -> String {
    script(project, commit, panel_env, "build")
}

/// The same with images that are built anew from newly downloaded base images.
pub fn rebuild_script(project: &Project, commit: Option<&str>, panel_env: bool) -> String {
    script(project, commit, panel_env, "build --pull --no-cache")
}

fn script(project: &Project, commit: Option<&str>, panel_env: bool, build: &str) -> String {
    let mut script = format!("cd {} && ", project.deploy_path);
    if let Some(ref pre) = project.pre_deploy {
        script.push_str(&format!("{} && ", pre));
    }
    if project.repo_url.is_some() {
        let target = match commit {
            Some(commit) => commit.to_string(),
            None => format!("origin/{}", project.branch),
        };
        script.push_str(&format!("git fetch origin && \\\ngit reset --hard {target} && "));
    }
    let compose = compose_command(project, panel_env);
    script.push_str(&format!(
        "{compose} pull && \\\n{compose} {build} && \\\necho '{REPLACING}' && \\\n{compose} up -d --force-recreate"
    ));
    script
}
