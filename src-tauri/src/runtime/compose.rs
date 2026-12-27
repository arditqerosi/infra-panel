//! Docker and Docker Compose on a server, driven over SSH.

use crate::events::{emit, Emitter};
use crate::k8s::logs::LogBatch;
use crate::k8s::quantity;
use crate::project::model::{DiscoveredProject, Project};
use crate::runtime::model::{
    split_id, workload_id, ContainerInfo, ContainerUsage, Instance, InstanceUsage, LogTarget,
    MetricsSnapshot, NodeUsage, ShellTarget, Snapshot, Workload,
};
use crate::runtime::shell::{self, ShellHandle};
use crate::runtime::Runtime;
use crate::server::model::Server;
use crate::server::service::{ssh_connect, ssh_session_long_lived};
use crate::ssh::{shell_quote, SshConnection};
use async_trait::async_trait;
use std::collections::BTreeMap;
use tokio_util::sync::CancellationToken;

const PS_FORMAT: &str = r#"{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Label "com.docker.compose.project"}}\t{{.Label "com.docker.compose.service"}}\t{{.Label "com.docker.compose.project.working_dir"}}\t{{.Label "com.docker.compose.project.config_files"}}"#;
const STATS_FORMAT: &str = r#"{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}"#;
const SHELL: &str = "command -v bash >/dev/null 2>&1 && exec bash || exec sh";

pub fn stats_command() -> String {
    format!("docker stats --no-stream --format {}", shell_quote(STATS_FORMAT))
}

pub struct ComposeRuntime {
    pub server: Server,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: String,
    pub service: String,
    pub working_dir: String,
    pub config_files: String,
}

impl Container {
    pub fn workload_id(&self) -> String {
        if self.project.is_empty() {
            workload_id("Container", "", &self.name)
        } else {
            workload_id("ComposeService", &self.project, &self.service)
        }
    }

    fn running(&self) -> bool {
        self.state == "running"
    }
}

pub fn parse_ps(output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            (fields.len() >= 9 && !fields[0].is_empty()).then(|| Container {
                id: fields[0].to_string(),
                name: fields[1].to_string(),
                image: fields[2].to_string(),
                state: fields[3].to_string(),
                status: fields[4].to_string(),
                project: fields[5].to_string(),
                service: fields[6].to_string(),
                working_dir: fields[7].to_string(),
                config_files: fields[8].trim().to_string(),
            })
        })
        .collect()
}

pub fn workloads_from(containers: &[Container]) -> Vec<Workload> {
    let mut groups: BTreeMap<String, Vec<&Container>> = BTreeMap::new();
    for container in containers {
        groups.entry(container.workload_id()).or_default().push(container);
    }

    groups
        .into_iter()
        .map(|(id, members)| {
            let first = members[0];
            let compose = !first.project.is_empty();
            let instances: Vec<Instance> = members
                .iter()
                .map(|c| Instance {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    namespace: c.project.clone(),
                    status: c.status.clone(),
                    ready: c.running() && !c.status.contains("unhealthy"),
                    containers: vec![ContainerInfo {
                        name: c.name.clone(),
                        image: c.image.clone(),
                        ready: c.running(),
                        state: c.state.clone(),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .collect();
            let desired = instances.len() as i32;
            let ready = instances.iter().filter(|i| i.ready).count() as i32;
            let (status, detail) = if ready == desired {
                ("healthy", None)
            } else if ready == 0 {
                ("stopped", Some(first.status.clone()))
            } else {
                ("degraded", Some(format!("{ready} of {desired} running")))
            };
            Workload {
                id,
                kind: if compose { "ComposeService" } else { "Container" }.to_string(),
                namespace: first.project.clone(),
                name: if compose { first.service.clone() } else { first.name.clone() },
                desired,
                ready,
                updated: desired,
                available: ready,
                status: status.to_string(),
                status_detail: detail,
                images: vec![first.image.clone()],
                scalable: compose,
                restartable: true,
                instances,
                ..Default::default()
            }
        })
        .collect()
}

/// `12.5%` of one core → millicores.
fn cpu_from_percent(value: &str) -> i64 {
    value
        .trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .map(|percent| (percent * 10.0).round() as i64)
        .unwrap_or(0)
}

/// Docker writes `123.4MiB`, `1.9GiB`, `512kB`, `0B`.
fn docker_bytes(value: &str) -> Option<i64> {
    let value = value.trim();
    let normal = if let Some(number) = value.strip_suffix("iB") {
        format!("{number}i")
    } else if let Some(number) = value.strip_suffix("kB") {
        format!("{number}k")
    } else if let Some(number) = value.strip_suffix('B') {
        number.to_string()
    } else {
        value.to_string()
    };
    quantity::bytes(&normal)
}

pub fn parse_stats(output: &str, containers: &[Container]) -> Vec<InstanceUsage> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 3 {
                return None;
            }
            let (used, limit) = fields[2].split_once('/').unwrap_or((fields[2], ""));
            let container = containers.iter().find(|c| c.name == fields[0]);
            let cpu_m = cpu_from_percent(fields[1]);
            let mem_bytes = docker_bytes(used).unwrap_or(0);
            Some(InstanceUsage {
                namespace: container.map(|c| c.project.clone()).unwrap_or_default(),
                name: fields[0].to_string(),
                workload_id: container.map(Container::workload_id),
                cpu_m,
                mem_bytes,
                mem_limit: docker_bytes(limit),
                containers: vec![ContainerUsage {
                    name: fields[0].to_string(),
                    cpu_m,
                    mem_bytes,
                }],
                ..Default::default()
            })
        })
        .collect()
}

/// The first line of `/proc/stat`, as (busy, total) jiffies.
fn cpu_sample(line: &str) -> Option<(f64, f64)> {
    let values: Vec<f64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let total: f64 = values.iter().sum();
    let idle = values[3] + values.get(4).copied().unwrap_or(0.0);
    Some((total - idle, total))
}

/// Reads the output of `HOST_COMMAND`.
pub fn parse_host(name: &str, output: &str) -> NodeUsage {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let cores = lines.first().and_then(|l| l.parse::<f64>().ok());
    let load = lines.get(1).and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok());
    let mem_total = lines.get(2).and_then(|l| l.parse::<i64>().ok());
    let mem_available = lines.get(3).and_then(|l| l.parse::<i64>().ok());
    let disk: Vec<&str> = lines.get(4).map(|l| l.split_whitespace().collect()).unwrap_or_default();
    let busy = match (
        lines.get(5).and_then(|l| cpu_sample(l)),
        lines.get(6).and_then(|l| cpu_sample(l)),
    ) {
        (Some((busy_a, total_a)), Some((busy_b, total_b))) if total_b > total_a => {
            Some((busy_b - busy_a) / (total_b - total_a))
        }
        _ => None,
    };

    NodeUsage {
        name: name.to_string(),
        cpu_m: cores.zip(busy).map(|(cores, busy)| (cores * busy * 1000.0).round() as i64),
        cpu_capacity_m: cores.map(|c| (c * 1000.0) as i64),
        mem_bytes: mem_total.zip(mem_available).map(|(total, available)| (total - available) * 1024),
        mem_capacity: mem_total.map(|kb| kb * 1024),
        disk_used: disk.get(2).and_then(|v| v.parse::<i64>().ok()).map(|kb| kb * 1024),
        disk_capacity: disk.get(1).and_then(|v| v.parse::<i64>().ok()).map(|kb| kb * 1024),
        load,
    }
}

pub(crate) const HOST_COMMAND: &str = "nproc; cat /proc/loadavg; awk '/^MemTotal:/ {print $2}' /proc/meminfo; awk '/^MemAvailable:/ {print $2}' /proc/meminfo; df -Pk / | tail -1; head -1 /proc/stat; sleep 0.5; head -1 /proc/stat";

impl ComposeRuntime {
    async fn connect(&self) -> Result<SshConnection, String> {
        ssh_connect(&self.server).await
    }

    async fn containers(&self, conn: &SshConnection) -> Result<Vec<Container>, String> {
        let output = conn
            .execute(&format!("docker ps -a --no-trunc --format {}", shell_quote(PS_FORMAT)))
            .await
            .map_err(|e| e.to_string())?;
        Ok(parse_ps(&output))
    }
}

#[async_trait]
impl Runtime for ComposeRuntime {
    async fn workloads(&self) -> Result<Snapshot, String> {
        let conn = self.connect().await?;
        let workloads = workloads_from(&self.containers(&conn).await?);
        let mut namespaces: Vec<String> = workloads.iter().map(|w| w.namespace.clone()).collect();
        namespaces.sort();
        namespaces.dedup();
        Ok(Snapshot {
            at: chrono::Utc::now().to_rfc3339(),
            workloads,
            namespaces,
            ..Default::default()
        })
    }

    async fn logs(&self, target: LogTarget, emitter: Emitter, event: String, cancel: CancellationToken) {
        let fail = |error: String| {
            emit(&emitter, &event, &LogBatch { lines: Vec::new(), done: true, error: Some(error) });
        };
        let conn = match self.connect().await {
            Ok(conn) => conn,
            Err(e) => return fail(e),
        };
        let command = format!(
            "docker logs --tail {} {}{}",
            target.tail.unwrap_or(500),
            if target.previous { "" } else { "-f " },
            shell_quote(&target.instance)
        );
        // Output arrives in arbitrary chunks: only whole lines are sent on.
        let mut partial = String::new();
        let result = conn
            .execute_streaming_until(
                &command,
                |chunk| {
                    partial.push_str(&chunk);
                    if let Some(end) = partial.rfind('\n') {
                        let lines = partial[..end].lines().map(str::to_string).collect();
                        partial = partial[end + 1..].to_string();
                        emit(&emitter, &event, &LogBatch { lines, done: false, error: None });
                    }
                },
                cancel.clone(),
            )
            .await;
        if cancel.is_cancelled() {
            return;
        }
        emit(
            &emitter,
            &event,
            &LogBatch {
                lines: if partial.is_empty() { Vec::new() } else { vec![partial] },
                done: true,
                error: result.err().map(|e| e.to_string()),
            },
        );
    }

    async fn shell(&self, target: ShellTarget, emitter: Emitter, session_id: String) -> Result<ShellHandle, String> {
        let session = ssh_session_long_lived(&self.server).await?;
        let command = format!(
            "docker exec -it {} sh -c {}",
            shell_quote(&target.instance),
            shell_quote(SHELL)
        );
        let pty = session
            .start_pty_command(target.cols as u32, target.rows as u32, &command)
            .await
            .map_err(|e| e.to_string())?;
        Ok(shell::over_ssh(session, pty, emitter, session_id))
    }

    async fn scale(&self, workload_id: &str, replicas: i32) -> Result<(), String> {
        let (kind, project, service) = split_id(workload_id)?;
        if kind != "ComposeService" {
            return Err("Only a Compose service can be scaled".to_string());
        }
        if replicas < 0 {
            return Err("Replicas cannot be negative".to_string());
        }
        let conn = self.connect().await?;
        let containers = self.containers(&conn).await?;
        let member = containers
            .iter()
            .find(|c| c.project == project && c.service == service)
            .ok_or_else(|| format!("No container of {service} to read the Compose project from"))?;
        let files: String = member
            .config_files
            .split(',')
            .filter(|f| !f.is_empty())
            .map(|f| format!("-f {} ", shell_quote(f)))
            .collect();
        let command = format!(
            "cd {} && docker compose {files}up -d --no-recreate --scale {}={replicas} {}",
            shell_quote(&member.working_dir),
            shell_quote(service),
            shell_quote(service),
        );
        conn.execute(&command).await.map(|_| ()).map_err(|e| e.to_string())
    }

    async fn restart(&self, workload_id: &str) -> Result<(), String> {
        let conn = self.connect().await?;
        let ids: Vec<String> = self
            .containers(&conn)
            .await?
            .iter()
            .filter(|c| c.workload_id() == workload_id)
            .map(|c| shell_quote(&c.id))
            .collect();
        if ids.is_empty() {
            return Err(format!("Nothing runs as {workload_id}"));
        }
        conn.execute(&format!("docker restart {}", ids.join(" ")))
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn metrics(&self) -> Result<MetricsSnapshot, String> {
        let conn = self.connect().await?;
        let containers = self.containers(&conn).await?;
        let stats = conn
            .execute(&stats_command())
            .await
            .map_err(|e| e.to_string())?;
        let host = conn.execute(HOST_COMMAND).await.map_err(|e| e.to_string())?;
        Ok(MetricsSnapshot {
            at: chrono::Utc::now().to_rfc3339(),
            nodes: vec![parse_host(&self.server.name, &host)],
            instances: parse_stats(&stats, &containers),
            volumes: Vec::new(),
            error: None,
        })
    }
}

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

/// Finds the Compose projects that already exist on a server.
pub async fn discover(conn: &SshConnection) -> Result<Vec<DiscoveredProject>, String> {
    let find_cmd = r#"find /home /opt /srv /var /root -maxdepth 5 \( -name "docker-compose.yml" -o -name "docker-compose.yaml" -o -name "compose.yml" -o -name "compose.yaml" \) -type f 2>/dev/null || true"#;

    let output = conn.execute(find_cmd).await.map_err(|e| e.to_string())?;

    let mut discovered = Vec::new();

    for line in output.lines() {
        let path = line.trim();
        if path.is_empty() {
            continue;
        }

        let compose_file = std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let deploy_path = std::path::Path::new(path)
            .parent()
            .unwrap_or(std::path::Path::new("/"))
            .to_string_lossy()
            .to_string();

        let name = std::path::Path::new(&deploy_path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        let cat_cmd = format!(
            "grep -E '^  [a-zA-Z]' {} 2>/dev/null | sed 's/:.*//' | tr -d ' ' || true",
            path
        );
        let services_output = conn.execute(&cat_cmd).await.unwrap_or_default();
        let services: Vec<String> = services_output
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        discovered.push(DiscoveredProject {
            name: if name.is_empty() {
                "unknown".to_string()
            } else {
                name
            },
            deploy_path,
            compose_file,
            services,
        });
    }

    Ok(discovered)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PS: &str = "aaa111\tshop-web-1\tnginx:1.27\trunning\tUp 2 hours\tshop\tweb\t/srv/shop\t/srv/shop/compose.yml\n\
bbb222\tshop-web-2\tnginx:1.27\texited\tExited (1) 3 minutes ago\tshop\tweb\t/srv/shop\t/srv/shop/compose.yml\n\
ccc333\tshop-db-1\tpostgres:17\trunning\tUp 2 hours (healthy)\tshop\tdb\t/srv/shop\t/srv/shop/compose.yml\n\
ddd444\twatchtower\tcontainrrr/watchtower\trunning\tUp 5 days\t\t\t\t\n";

    #[test]
    fn groups_containers_into_services() {
        let workloads = workloads_from(&parse_ps(PS));
        assert_eq!(workloads.len(), 3);

        let web = workloads.iter().find(|w| w.id == "ComposeService/shop/web").unwrap();
        assert_eq!((web.desired, web.ready), (2, 1));
        assert_eq!(web.status, "degraded");
        assert!(web.scalable);

        let db = workloads.iter().find(|w| w.name == "db").unwrap();
        assert_eq!(db.status, "healthy");

        let lone = workloads.iter().find(|w| w.kind == "Container").unwrap();
        assert_eq!(lone.id, "Container//watchtower");
        assert!(!lone.scalable);
    }

    #[test]
    fn reads_docker_stats() {
        let containers = parse_ps(PS);
        let usage = parse_stats(
            "shop-web-1\t12.50%\t123.4MiB / 1.9GiB\nwatchtower\t0.00%\t8MiB / 7.6GiB\n",
            &containers,
        );
        assert_eq!(usage[0].cpu_m, 125);
        assert_eq!(usage[0].mem_bytes, 129394278);
        assert_eq!(usage[0].mem_limit, Some(2040109466));
        assert_eq!(usage[0].workload_id.as_deref(), Some("ComposeService/shop/web"));
        assert_eq!(usage[1].workload_id.as_deref(), Some("Container//watchtower"));
    }

    #[test]
    fn reads_the_host() {
        let host = parse_host(
            "web-1",
            "4\n0.52 0.40 0.35 1/312 9911\n8000000\n6000000\n/dev/sda1 100000 40000 60000 40% /\ncpu 100 0 100 800 0 0 0 0\ncpu 150 0 150 900 0 0 0 0\n",
        );
        assert_eq!(host.cpu_capacity_m, Some(4000));
        // 100 busy jiffies out of 200 between the two samples: half of 4 cores.
        assert_eq!(host.cpu_m, Some(2000));
        assert_eq!(host.mem_bytes, Some(2000000 * 1024));
        assert_eq!(host.mem_capacity, Some(8000000 * 1024));
        assert_eq!(host.disk_used, Some(40000 * 1024));
        assert_eq!(host.load, Some(0.52));
    }

    #[test]
    fn the_old_containers_run_until_the_new_images_are_built() {
        let project = Project {
            id: "p".into(),
            server_id: "s".into(),
            name: "shop".into(),
            repo_url: Some("git@example.com:shop.git".into()),
            branch: "main".into(),
            deploy_path: "/srv/shop".into(),
            compose_file: "compose.yml".into(),
            pre_deploy: Some("make backup".into()),
            post_deploy: Some("make smoke".into()),
            auto_deploy: false,
            discovered: false,
            environment: None,
            backup_before_deploy: false,
            backup_schedule: None,
            backup_hour: 3,
            backup_copy_to: None,
            deployed_by: "app".into(),
            only_when_ci_passed: false,
            created_at: String::new(),
        };
        assert_eq!(
            deploy_script(&project, None, false),
            "cd /srv/shop && make backup && git fetch origin && \\\ngit reset --hard origin/main && docker compose -f compose.yml pull && \\\ndocker compose -f compose.yml build && \\\necho 'Built. Replacing the containers...' && \\\ndocker compose -f compose.yml up -d --force-recreate"
        );

        assert_eq!(
            rebuild_script(&project, None, false),
            deploy_script(&project, None, false).replace("compose.yml build &&", "compose.yml build --pull --no-cache &&")
        );

        let commit = "a".repeat(40);
        let rollback = deploy_script(&project, Some(&commit), true);
        assert!(rollback.contains(&format!("git reset --hard {commit} && ")));
        assert!(rollback.contains("--env-file .env.panel -f compose.yml up -d --force-recreate"));
        assert_eq!(rollback.matches("[ -f .env ] && echo").count(), 3);
    }
}
