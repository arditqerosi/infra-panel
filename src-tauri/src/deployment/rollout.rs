//! Watches the new containers of a deploy come up, and puts the old version back when they do not.

use crate::project::env::ENV_FILE;
use crate::project::model::Project;
use crate::runtime::compose::compose_command;
use crate::ssh::{shell_quote, SshConnection};
use std::collections::BTreeSet;
use std::time::Duration;

const LOOK_EVERY: Duration = Duration::from_secs(3);
/// Looks in a row without trouble before a deploy counts as good.
const CALM_LOOKS: u32 = 4;
/// A slow start (a health check with a long start period) is given this long.
const LOOKS: u32 = 100;
/// Once or twice is normal for a service that waits for its database.
const TOO_MANY_RESTARTS: u32 = 3;

/// With real tabs: `docker inspect` does not read `\t`, as `docker ps` does.
const FORMAT: &str = "{{index .Config.Labels \"com.docker.compose.service\"}}\t{{.Config.Image}}\t{{.Image}}\t{{.State.Status}}\t{{.State.ExitCode}}\t{{if .State.Health}}{{.State.Health.Status}}{{end}}\t{{.RestartCount}}\t{{.HostConfig.RestartPolicy.Name}}";

#[derive(Debug, Clone, PartialEq)]
struct Container {
    service: String,
    image: String,
    image_id: String,
    state: String,
    exit_code: String,
    health: String,
    restarts: u32,
    policy: String,
}

fn parse(output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let [service, image, image_id, state, exit_code, health, restarts, policy] = fields[..] else { return None };
            Some(Container {
                service: service.to_string(),
                image: image.to_string(),
                image_id: image_id.to_string(),
                state: state.to_string(),
                exit_code: exit_code.to_string(),
                health: health.to_string(),
                restarts: restarts.parse().unwrap_or(0),
                policy: policy.to_string(),
            })
        })
        .collect()
}

/// Why a container will not come up by itself any more.
fn broken(c: &Container) -> Option<String> {
    let comes_back = matches!(c.policy.as_str(), "always" | "unless-stopped" | "on-failure");
    let why = match c.state.as_str() {
        "dead" => "is dead".to_string(),
        "exited" if c.exit_code != "0" && !comes_back => format!("stopped (exit code {})", c.exit_code),
        // Docker says so only after its own retries.
        _ if c.health == "unhealthy" => "is unhealthy".to_string(),
        _ if c.restarts >= TOO_MANY_RESTARTS => "keeps restarting".to_string(),
        _ => return None,
    };
    Some(format!("{} {why}", c.service))
}

/// Not broken, but not up either.
fn pending(c: &Container) -> bool {
    c.health == "starting" || !(c.state == "running" || (c.state == "exited" && c.exit_code == "0"))
}

/// How a project was before a deploy.
#[derive(Debug, Default, PartialEq)]
pub struct Before {
    commit: Option<String>,
    /// Image name and the id it stood for.
    images: Vec<(String, String)>,
    /// Services that were already in trouble: a deploy is not blamed for them.
    troubled: BTreeSet<String>,
}

impl Before {
    fn read(output: &str) -> Self {
        let (commit, containers) = output.split_once('\n').unwrap_or((output, ""));
        let containers = parse(containers);
        let mut images: Vec<(String, String)> = containers
            .iter()
            // A name with a digest always means the same image.
            .filter(|c| !c.image.contains('@') && !c.image.starts_with("sha256:"))
            .map(|c| (c.image.clone(), c.image_id.clone()))
            .collect();
        images.sort();
        images.dedup();
        Self {
            commit: Some(commit.trim().to_string()).filter(|c| super::service::is_commit(c)),
            images,
            troubled: containers
                .iter()
                .filter(|c| broken(c).is_some() || c.state == "restarting")
                .map(|c| c.service.clone())
                .collect(),
        }
    }

    /// Nothing ran here before, so there is nothing to go back to.
    pub fn is_first(&self) -> bool {
        self.images.is_empty()
    }
}

fn inspect(compose: &str) -> String {
    format!("ids=$({compose} ps -aq 2>/dev/null); [ -z \"$ids\" ] || docker inspect --format {} $ids", shell_quote(FORMAT))
}

fn kept_env() -> String {
    format!("{ENV_FILE}.before")
}

/// Before the variables are written: a wrong new value must not follow into the old version.
pub async fn keep_variables(conn: &SshConnection, project: &Project) -> Result<(), String> {
    let kept = kept_env();
    conn.execute(&format!("cd {} && rm -f {kept} && {{ [ ! -f {ENV_FILE} ] || cp -p {ENV_FILE} {kept}; }}", project.deploy_path))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub async fn drop_variables(conn: &SshConnection, project: &Project) {
    let _ = conn.execute(&format!("cd {} && rm -f {}", project.deploy_path, kept_env())).await;
}

pub async fn look_before(conn: &SshConnection, project: &Project, panel_env: bool) -> Result<Before, String> {
    let command = format!(
        "cd {} && {{ git rev-parse HEAD 2>/dev/null || echo none; }} && {{ {}; }}",
        project.deploy_path,
        inspect(&compose_command(project, panel_env))
    );
    let output = conn.execute_full(&command).await.map_err(|e| e.to_string())?;
    Ok(Before::read(&output.stdout))
}

/// A name for each image that ran before.
fn kept_images<'a>(project: &'a Project, before: &'a Before) -> impl Iterator<Item = (String, &'a str)> {
    before.images.iter().enumerate().map(|(index, (_, id))| (shell_quote(&format!("deployment-before:{}-{index}", project.id)), id.as_str()))
}

/// Docker's containerd image store deletes an image when a build takes over its last name, also
/// while a container runs from it. Then there would be nothing to go back to.
pub async fn keep_images(conn: &SshConnection, project: &Project, before: &Before) {
    for (name, id) in kept_images(project, before) {
        let _ = conn.execute(&format!("docker tag {} {name}", shell_quote(id))).await;
    }
}

pub async fn drop_images(conn: &SshConnection, project: &Project, before: &Before) {
    for (name, _) in kept_images(project, before) {
        let _ = conn.execute(&format!("docker rmi {name}")).await;
    }
}

/// Waits until the containers are up and stay up. The error names those that did not.
pub async fn wait_until_up(conn: &SshConnection, project: &Project, panel_env: bool, before: &Before) -> Result<(), String> {
    let command = format!("cd {} && {{ {}; }}", project.deploy_path, inspect(&compose_command(project, panel_env)));
    let mut calm = 0;
    let mut restarts = None;
    let mut waiting = Vec::new();
    for _ in 0..LOOKS {
        let output = conn.execute_full(&command).await.map_err(|e| e.to_string())?;
        if output.status != 0 {
            return Err(format!("The containers cannot be checked: {}", output.stderr.trim()));
        }
        let containers = parse(&output.stdout);
        // Without this, an answer that cannot be read would look like a good deploy.
        if containers.is_empty() {
            return Err("No container was started".to_string());
        }
        let containers: Vec<Container> =
            containers.into_iter().filter(|c| !before.troubled.contains(&c.service)).collect();
        let broken: Vec<String> = containers.iter().filter_map(broken).collect();
        if !broken.is_empty() {
            return Err(broken.join(", "));
        }
        waiting = containers.iter().filter(|c| pending(c)).map(|c| c.service.clone()).collect();
        let count = containers.iter().map(|c| c.restarts).sum::<u32>();
        calm = if waiting.is_empty() && restarts == Some(count) { calm + 1 } else { 0 };
        restarts = Some(count);
        if calm >= CALM_LOOKS {
            return Ok(());
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
    Err(if waiting.is_empty() { "The containers do not stay up".to_string() } else { format!("Still not up: {}", waiting.join(", ")) })
}

/// The files and images go back in both cases, so that a later restart does not start half of the
/// new version. The containers are only touched when they were replaced.
fn restore_script(project: &Project, panel_env: bool, before: &Before, replaced: bool) -> String {
    let mut steps = vec![format!("cd {}", project.deploy_path)];
    if let (Some(commit), true) = (&before.commit, project.repo_url.is_some()) {
        // A deploy that failed before it changed the code must not throw away local changes.
        steps.push(format!("{{ [ \"$(git rev-parse HEAD)\" = {commit} ] || git reset -q --hard {commit}; }}"));
    }
    for (name, id) in &before.images {
        steps.push(format!("docker tag {} {}", shell_quote(id), shell_quote(name)));
    }
    let kept = kept_env();
    steps.push(format!("{{ [ ! -f {kept} ] || mv -f {kept} {ENV_FILE}; }}"));
    if replaced {
        steps.push(format!("{} up -d --force-recreate --no-build", compose_command(project, panel_env)));
    }
    steps.join(" && ")
}

pub async fn restore(conn: &SshConnection, project: &Project, panel_env: bool, before: &Before, replaced: bool) -> Result<(), String> {
    let output = conn
        .execute_full(&restore_script(project, panel_env, before, replaced))
        .await
        .map_err(|e| e.to_string())?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    Ok(())
}

/// The last lines of the containers that failed: they are gone after the old version is back.
pub async fn last_words(conn: &SshConnection, project: &Project, panel_env: bool) -> Vec<String> {
    let command = format!("cd {} && {} logs --no-color --tail 25 2>&1 | tail -n 100", project.deploy_path, compose_command(project, panel_env));
    conn.execute(&command).await.unwrap_or_default().lines().map(str::to_string).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn line(service: &str, state: &str, exit: u32, health: &str, restarts: u32, policy: &str) -> String {
        format!("{service}\tshop-{service}\tsha256:{service}\t{state}\t{exit}\t{health}\t{restarts}\t{policy}\n")
    }

    fn one(state: &str, exit: u32, health: &str, restarts: u32, policy: &str) -> Container {
        parse(&line("web", state, exit, health, restarts, policy)).remove(0)
    }

    #[test]
    fn tells_broken_from_still_starting() {
        for (container, is_broken, is_pending) in [
            (one("running", 0, "", 0, "always"), false, false),
            (one("running", 0, "healthy", 1, "always"), false, false),
            (one("running", 0, "starting", 0, "always"), false, true),
            (one("running", 0, "unhealthy", 0, "always"), true, false),
            // A migration that ran and ended.
            (one("exited", 0, "", 0, "no"), false, false),
            (one("exited", 1, "", 0, "no"), true, true),
            (one("restarting", 1, "", 1, "always"), false, true),
            (one("restarting", 1, "", 3, "always"), true, true),
        ] {
            assert_eq!((broken(&container).is_some(), pending(&container)), (is_broken, is_pending), "{container:?}");
        }
    }

    #[test]
    fn remembers_what_ran_before() {
        let commit = "a".repeat(40);
        let output = format!(
            "{commit}\n{}{}pinned\tnginx@sha256:1\tsha256:1\trunning\t0\t\t0\tno\n",
            line("web", "running", 0, "", 0, "no"),
            line("old", "exited", 1, "", 0, "no")
        );
        let before = Before::read(&output);
        assert_eq!(before.commit, Some(commit));
        assert_eq!(before.images.len(), 2);
        assert_eq!(before.troubled, BTreeSet::from(["old".to_string()]));
        assert!(Before::read("none\n").is_first());
    }
}
