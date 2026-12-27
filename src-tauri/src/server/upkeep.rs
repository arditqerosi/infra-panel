//! What installing updates and restarting a server share: work as root, what must not be cut off,
//! and which containers come back by themselves.

use crate::backup::service as backup;
use crate::db::DbPool;
use crate::error::map_err;
use crate::server::model::Server;
use crate::server::security::AS_ROOT;
use crate::server::{install_updates, restart};
use crate::ssh::{shell_quote, CommandOutput, SshSession};
use serde::Serialize;
use std::time::Duration;

pub(super) const SECTION: &str = "---section---";
/// Exit code of `with_root` when the user may not become root.
const NO_ROOT: u32 = 77;

/// Shell function: prints which program holds a lock of apt or dpkg, and fails when none does.
/// The kernel lists the locks by inode, so this neither takes one nor needs `fuser`.
pub(super) const HOLDER: &str = r#"holder() {
  for file in /var/lib/dpkg/lock-frontend /var/lib/dpkg/lock /var/cache/apt/archives/lock /var/lib/apt/lists/lock; do
    inode=$(stat -c %i "$file" 2>/dev/null) || continue
    pid=$(awk -v inode="$inode" '$2 == "POSIX" { n = split($6, part, ":"); if (part[n] == inode) { print $5; exit } }' /proc/locks 2>/dev/null)
    [ -n "$pid" ] || continue
    cat "/proc/$pid/comm" 2>/dev/null || echo 'another program'
    return 0
  done
  return 1
}"#;

/// Runs a script in which `root <command>` works as root.
pub(super) async fn with_root(session: &SshSession, server: &Server, script: &str, within: Duration) -> Result<CommandOutput, String> {
    let script = format!("{AS_ROOT}\nroot true || exit {NO_ROOT}\n{script}");
    let output = tokio::time::timeout(within, session.execute_full(&format!("sh -c {}", shell_quote(&script))))
        .await
        .map_err(|_| "The server did not answer in time".to_string())?
        .map_err(map_err)?;
    if output.status == NO_ROOT {
        return Err(format!(
            "This needs root. The user {} may not use sudo without a password on this server: allow that in /etc/sudoers.d, or let the app sign in as root.",
            server.username
        ));
    }
    Ok(output)
}

/// A whole script as root.
pub(super) async fn as_root(session: &SshSession, server: &Server, script: &str, within: Duration) -> Result<CommandOutput, String> {
    with_root(session, server, &format!("root sh -c {}", shell_quote(script)), within).await
}

/// The name of a program, as a person knows it. The kernel cuts names off after 15 characters.
pub(super) fn program(name: &str) -> String {
    match name.trim() {
        "unattended-upgr" => "the server's automatic updates (unattended-upgrades)".to_string(),
        name => name.to_string(),
    }
}

/// What the app does on this server that a deploy must not run into.
pub fn doing(server_id: &str) -> Option<&'static str> {
    if restart::is_running(server_id) {
        return Some("This server is being restarted");
    }
    install_updates::is_running(server_id).then_some("Updates are being installed on this server")
}

/// What runs on the server, or through it, and would be cut off.
pub(super) async fn in_the_way(pool: &DbPool, server_id: &str) -> Result<Option<String>, String> {
    let deploying: Option<String> = sqlx::query_scalar(
        "SELECT p.name FROM deployments d JOIN projects p ON p.id = d.project_id WHERE d.status = 'running' AND p.server_id = ?1
         UNION ALL
         SELECT c.name FROM pipeline_runs r JOIN clusters c ON c.id = r.cluster_id WHERE r.status = 'running' AND c.server_id = ?1
         LIMIT 1",
    )
    .bind(server_id)
    .fetch_optional(pool)
    .await
    .map_err(map_err)?;
    if let Some(name) = deploying {
        return Ok(Some(format!("A deploy of {name} is running. Try again when it has ended.")));
    }
    let backed_up: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, name FROM projects WHERE server_id = ?1 OR backup_copy_to = ?1
         UNION ALL
         SELECT c.id, c.name FROM clusters c LEFT JOIN cluster_backups b ON b.cluster_id = c.id WHERE c.server_id = ?1 OR b.copy_to = ?1",
    )
    .bind(server_id)
    .fetch_all(pool)
    .await
    .map_err(map_err)?;
    let busy = backed_up.into_iter().find(|(id, _)| backup::is_busy(id));
    Ok(busy.map(|(_, name)| format!("A backup or a restore of {name} is running. Try again when it has ended.")))
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AtBoot {
    Yes,
    No,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunningContainer {
    pub name: String,
    /// `no`, `on-failure`, `always` or `unless-stopped`
    pub policy: String,
    /// Docker starts it again after it was stopped itself.
    pub comes_back: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Docker {
    pub at_boot: AtBoot,
    pub running: Vec<RunningContainer>,
    /// Stopped now, and started by Docker the next time it starts.
    pub starts: Vec<String>,
}

/// For `with_root`. Docker is asked as the user first: it may be one of its own (rootless).
/// A task of a swarm goes by the name of its service, because its container gets a new one.
pub(super) const DOCKER: &str = r#"if command -v docker >/dev/null 2>&1; then
  if docker ps >/dev/null 2>&1; then d=docker; else d='root docker'; fi
  if ids=$($d ps -aq 2>/dev/null); then
    boot=unknown
    if $d info --format '{{.SecurityOptions}}' 2>/dev/null | grep -q rootless; then
      boot=no
      systemctl --user is-enabled docker.service >/dev/null 2>&1 && [ -e "/var/lib/systemd/linger/$(id -un)" ] && boot=yes
    elif command -v systemctl >/dev/null 2>&1; then
      for unit in docker.service snap.docker.dockerd.service; do
        case $(systemctl is-enabled "$unit" 2>/dev/null) in
          enabled*|static|generated|alias) boot=yes;;
          disabled|masked) [ $boot = yes ] || boot=no;;
        esac
      done
    elif command -v rc-update >/dev/null 2>&1; then
      boot=no; rc-update show default 2>/dev/null | grep -qw docker && boot=yes
    fi
    echo $boot
    [ -z "$ids" ] || $d inspect --type container --format '{{with index .Config.Labels "com.docker.swarm.service.name"}}{{.}}{{else}}{{$.Name}}{{end}}	{{with index .Config.Labels "com.docker.swarm.service.name"}}swarm{{else}}{{$.HostConfig.RestartPolicy.Name}}{{end}}	{{.State.Status}}' $ids 2>/dev/null
  fi
fi
true"#;

/// `None` = no Docker there, or it does not answer.
pub(super) fn read_docker(text: &str) -> Option<Docker> {
    let mut lines = text.lines().map(|line| line.trim_end_matches('\r')).filter(|line| !line.is_empty());
    let at_boot = match lines.next()? {
        "yes" => AtBoot::Yes,
        "no" => AtBoot::No,
        _ => AtBoot::Unknown,
    };
    let mut docker = Docker { at_boot, running: Vec::new(), starts: Vec::new() };
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        let [name, policy, state] = fields[..] else { continue };
        let name = name.trim_start_matches('/').to_string();
        let policy = if policy.is_empty() { "no" } else { policy };
        if matches!(state, "running" | "restarting" | "paused") {
            // Docker does not promise it for `on-failure`: it depends on how the program ended.
            let comes_back = matches!(policy, "always" | "unless-stopped" | "swarm");
            docker.running.push(RunningContainer { name, policy: policy.to_string(), comes_back });
        } else if state == "exited" && policy == "always" {
            docker.starts.push(name);
        }
    }
    docker.running.sort_by(|a, b| a.name.cmp(&b.name));
    docker.running.dedup_by(|a, b| a.name == b.name);
    docker.starts.sort();
    Some(docker)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_containers_come_back() {
        let text = "yes\n/web\talways\trunning\n/db\tunless-stopped\trunning\n/job\ton-failure\trunning\n/tool\tno\trunning\n/old\talways\texited\n/off\tunless-stopped\texited\n/new\talways\tcreated\nshop_api\tswarm\trunning\nshop_api\tswarm\trunning\nshop_api\tswarm\texited\n";
        let docker = read_docker(text).unwrap();
        let of = |back: bool| docker.running.iter().filter(|c| c.comes_back == back).map(|c| c.name.as_str()).collect::<Vec<_>>();
        assert_eq!(of(true), ["db", "shop_api", "web"]);
        assert_eq!(of(false), ["job", "tool"]);
        assert_eq!(docker.starts, ["old"]);
        assert_eq!(docker.at_boot, AtBoot::Yes);
        assert_eq!(read_docker("\n"), None);
        assert_eq!(read_docker("unknown\n").unwrap().running, []);
    }

    #[tokio::test]
    async fn a_deploy_or_a_backup_is_in_the_way() {
        let pool = crate::live_tests::pool().await;
        for sql in [
            "INSERT INTO servers (id, name, host, username, created_at) VALUES ('s', 's', 'h', 'u', ''), ('t', 't', 'h', 'u', '')",
            "INSERT INTO projects (id, server_id, name, deploy_path, backup_copy_to, created_at) VALUES ('upkeep-p', 's', 'shop', '/srv', 't', '')",
            "INSERT INTO deployments (id, project_id, status, started_at) VALUES ('1', 'upkeep-p', 'success', '')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        assert_eq!(in_the_way(&pool, "s").await.unwrap(), None);
        {
            let _busy = backup::Busy::start("upkeep-p").unwrap();
            assert!(in_the_way(&pool, "s").await.unwrap().unwrap().contains("backup"));
            // Its backups are copied there.
            assert!(in_the_way(&pool, "t").await.unwrap().is_some());
        }
        sqlx::query("UPDATE deployments SET status = 'running'").execute(&pool).await.unwrap();
        assert!(in_the_way(&pool, "s").await.unwrap().unwrap().contains("deploy of shop"));
        assert_eq!(in_the_way(&pool, "t").await.unwrap(), None);
    }
}
