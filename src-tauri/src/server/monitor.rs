//! Watches every server in the background: is it reachable, is its disk filling up, is a
//! container down. The connection of a server is kept between looks, so a look is one command
//! and not a new sign-in each minute.

use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::health::Tracker;
use crate::limits::{self, Limits, Owner};
use crate::notify;
use crate::runtime::compose::{parse_host, parse_stats, stats_command, HOST_COMMAND};
use crate::runtime::model::{InstanceUsage, NodeUsage};
use crate::server::{container_history, history};
use crate::server::model::Server;
use crate::server::service;
use crate::ssh::{shell_quote, SshSession};
use crate::tray;
use futures::StreamExt;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{Mutex, Notify};

const EVERY: Duration = Duration::from_secs(60);
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// A server that refused the sign-in is left alone this long: servers block an address that keeps
/// failing, and the keychain would ask the person again at every look.
const AFTER_REFUSAL: Duration = Duration::from_secs(30 * 60);
const AT_ONCE: usize = 4;
const CLEAN_EVERY: Duration = Duration::from_secs(60 * 60);

/// What was told as too much counts as that until it is this far below the limit, so a value that
/// moves around the limit is told once.
pub(crate) const FINE_AGAIN: f64 = 3.0;
/// CPU and memory jump, so they must be over the limit for this many looks (minutes) in a row.
const BUSY_LOOKS: u32 = 5;

const CONTAINERS: &str = "---containers---";
const INSPECT_FORMAT: &str = "{{.Name}}\t{{.HostConfig.RestartPolicy.Name}}\t{{.State.Status}}\t{{.State.ExitCode}}\t{{if .State.Health}}{{.State.Health.Status}}{{end}}";

#[derive(Debug, Clone, Default, Serialize)]
pub struct ServerHealth {
    pub at: String,
    pub reachable: bool,
    /// Why it could not be looked at.
    pub error: Option<String>,
    pub host: Option<NodeUsage>,
    /// `None` = no Docker there, or the user may not use it.
    pub containers: Option<usize>,
    pub problems: Vec<String>,
}

#[derive(Default)]
pub struct ServerMonitor {
    health: Mutex<HashMap<String, ServerHealth>>,
    sessions: Mutex<HashMap<String, SshSession>>,
    refused: Mutex<HashMap<String, (Instant, String)>>,
    /// Servers that are away because a person restarts one, and until when that is believed.
    away: Mutex<HashMap<String, Instant>>,
    /// Restarts whose end was told, and whether the server came back.
    told: Mutex<HashMap<String, bool>>,
    wake: Notify,
}

pub type SharedServerMonitor = Arc<ServerMonitor>;

impl ServerMonitor {
    pub async fn health(&self) -> HashMap<String, ServerHealth> {
        self.health.lock().await.clone()
    }

    /// The server was edited: what was known about it no longer counts.
    pub async fn look_again(&self, server_id: &str) {
        self.sessions.lock().await.remove(server_id);
        self.refused.lock().await.remove(server_id);
        self.health.lock().await.remove(server_id);
        self.wake.notify_one();
    }

    /// These servers are not looked at until `away_is_over`, or at most this long.
    pub async fn expect_away(&self, server_ids: &[String], at_most: Duration) {
        let until = Instant::now() + at_most;
        self.away.lock().await.extend(server_ids.iter().map(|id| (id.clone(), until)));
        self.wake.notify_one();
    }

    /// The restart of `server_id` ended, and the person was told how.
    pub async fn away_is_over(&self, server_id: &str, server_ids: &[String], came_back: bool) {
        self.told.lock().await.insert(server_id.to_string(), came_back);
        for id in server_ids {
            self.away.lock().await.remove(id);
            self.look_again(id).await;
        }
    }

    async fn is_away(&self, server_id: &str) -> bool {
        let mut away = self.away.lock().await;
        away.retain(|_, until| *until > Instant::now());
        away.contains_key(server_id)
    }

    /// What is wrong now was already told with the end of a restart. A server that came back and
    /// is gone again was not: that waits for a look that gets through.
    async fn is_told(&self, server_id: &str, reachable: bool) -> bool {
        let mut told = self.told.lock().await;
        let known = told.get(server_id).is_some_and(|came_back| !came_back || reachable);
        if known {
            told.remove(server_id);
        }
        known
    }
}

fn restarting() -> ServerHealth {
    ServerHealth {
        at: chrono::Utc::now().to_rfc3339(),
        problems: vec!["The server is away for a restart".to_string()],
        ..Default::default()
    }
}

#[derive(Debug)]
enum Failure {
    /// Nothing answered.
    Network(String),
    /// It answered and said no, or there is no credential to try.
    Refused(String),
}

impl Failure {
    fn text(&self) -> &str {
        match self {
            Failure::Network(text) | Failure::Refused(text) => text,
        }
    }
}

fn command() -> String {
    let script = format!(
        "{HOST_COMMAND}; echo '{CONTAINERS}'; command -v docker >/dev/null 2>&1 || exit 0
ids=$(docker ps -aq 2>/dev/null) || exit 0
echo ok
[ -z \"$ids\" ] || docker inspect --format '{INSPECT_FORMAT}' $ids 2>/dev/null
exit 0"
    );
    format!("sh -c {}", shell_quote(&script))
}

/// Containers in trouble, by name. One that ended by itself without an error did its job.
fn container_problems(lines: &[&str]) -> BTreeMap<String, String> {
    lines
        .iter()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [name, policy, state, exit_code, health] = fields[..] else { return None };
            let name = name.trim_start_matches('/');
            let kept_running = matches!(policy, "always" | "unless-stopped");
            let why = match state {
                "restarting" => "keeps restarting".to_string(),
                "dead" => "is dead".to_string(),
                // 143 is a normal stop.
                "exited" if kept_running || !matches!(exit_code, "0" | "143") => {
                    format!("stopped (exit code {exit_code})")
                }
                "running" if health == "unhealthy" => "is unhealthy".to_string(),
                _ => return None,
            };
            Some((format!("container:{name}"), format!("{name} {why}")))
        })
        .collect()
}

fn percent(used: Option<i64>, capacity: Option<i64>) -> Option<f64> {
    let (used, capacity) = (used?, capacity?);
    (capacity > 0).then(|| used as f64 * 100.0 / capacity as f64)
}

/// What is over its limit. `busy` counts the looks in a row.
pub(crate) fn usage_problems(
    host: &NodeUsage,
    limits: &Limits,
    before: &BTreeMap<String, String>,
    busy: &mut BTreeMap<&'static str, u32>,
) -> BTreeMap<String, String> {
    let disk = percent(host.disk_used, host.disk_capacity);
    let cpu = percent(host.cpu_m, host.cpu_capacity_m);
    let memory = percent(host.mem_bytes, host.mem_capacity);
    let mut problems = BTreeMap::new();
    for (key, value, limit, looks) in [("disk", disk, limits.disk, 1), ("cpu", cpu, limits.cpu, BUSY_LOOKS), ("memory", memory, limits.memory, BUSY_LOOKS)] {
        let (Some(value), Some(limit)) = (value, limit) else {
            busy.remove(key);
            continue;
        };
        let known = before.contains_key(key);
        let over = value >= if known { limit - FINE_AGAIN } else { limit };
        let count = busy.entry(key).or_default();
        *count = if over { *count + 1 } else { 0 };
        if over && (known || *count >= looks) {
            let text = match key {
                "disk" => format!("Disk is {value:.0}% full"),
                "cpu" => format!("CPU is at {value:.0}%"),
                _ => format!("Memory is {value:.0}% full"),
            };
            problems.insert(key.to_string(), text);
        }
    }
    problems
}

/// Reads the output of `command`. The problems come with a key that stays the same while the
/// text changes ("91% full", "92% full").
fn read(name: &str, output: &str, usage: impl FnOnce(&NodeUsage) -> BTreeMap<String, String>) -> (ServerHealth, BTreeMap<String, String>) {
    let (host, rest) = output.split_once(CONTAINERS).unwrap_or((output, ""));
    let host = parse_host(name, host);
    let lines: Vec<&str> = rest.lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty()).collect();
    let containers = (lines.first() == Some(&"ok")).then(|| lines.len() - 1);
    let mut problems = container_problems(lines.get(1..).unwrap_or_default());
    problems.extend(usage(&host));
    let health = ServerHealth {
        at: chrono::Utc::now().to_rfc3339(),
        reachable: true,
        error: None,
        host: Some(host),
        containers,
        problems: problems.values().cloned().collect(),
    };
    (health, problems)
}

async fn sign_in(server: &Server) -> Result<SshSession, Failure> {
    // The keychain may wait for the person, so it is asked outside the time limit.
    let owned = server.clone();
    tokio::task::spawn_blocking(move || service::credential_ready(&owned))
        .await
        .map_err(|e| Failure::Refused(e.to_string()))?
        .map_err(Failure::Refused)?;
    match tokio::time::timeout(ANSWER_WITHIN, service::ssh_session_long_lived(server)).await {
        Ok(Ok(session)) => Ok(session),
        Ok(Err(e)) if e.contains("Authentication failed") || e.contains("host key") => Err(Failure::Refused(e)),
        Ok(Err(e)) => Err(Failure::Network(e)),
        Err(_) => Err(Failure::Network(format!("No answer in {} s", ANSWER_WITHIN.as_secs()))),
    }
}

async fn look(monitor: &ServerMonitor, server: &Server) -> Result<String, Failure> {
    if let Some((at, why)) = monitor.refused.lock().await.get(&server.id) {
        if at.elapsed() < AFTER_REFUSAL {
            return Err(Failure::Refused(why.clone()));
        }
    }
    let kept = monitor.sessions.lock().await.remove(&server.id).filter(|session| !session.is_closed());
    // A kept connection may have died without a word: then a new one decides.
    if let Some(session) = kept {
        if let Ok(Ok(output)) = tokio::time::timeout(ANSWER_WITHIN, session.execute_full(&command())).await {
            monitor.sessions.lock().await.insert(server.id.clone(), session);
            return Ok(output.stdout);
        }
    }
    let result = match sign_in(server).await {
        Ok(session) => match tokio::time::timeout(ANSWER_WITHIN, session.execute_full(&command())).await {
            Ok(Ok(output)) => {
                monitor.sessions.lock().await.insert(server.id.clone(), session);
                Ok(output.stdout)
            }
            Ok(Err(e)) => Err(Failure::Network(e.to_string())),
            Err(_) => Err(Failure::Network(format!("No answer in {} s", ANSWER_WITHIN.as_secs()))),
        },
        Err(e) => Err(e),
    };
    let mut refused = monitor.refused.lock().await;
    match &result {
        Err(Failure::Refused(why)) => refused.insert(server.id.clone(), (Instant::now(), why.clone())),
        _ => refused.remove(&server.id),
    };
    result
}

/// What was wrong with a server, kept from look to look.
#[derive(Default)]
struct Memory {
    tracker: Tracker,
    problems: BTreeMap<String, String>,
    busy: BTreeMap<&'static str, u32>,
}

/// The state after one look at a server, and what is new in it.
fn after_look(memory: &mut Memory, server: &Server, limits: &Limits, seen: &Result<String, Failure>) -> (ServerHealth, Vec<String>) {
    let health = match seen {
        Ok(output) => {
            let Memory { problems: before, busy, .. } = memory;
            let (health, problems) = read(&server.name, output, |host| usage_problems(host, limits, before, busy));
            memory.problems = problems;
            health
        }
        Err(failure) => {
            // What was wrong before is not known to be better.
            let text = match failure {
                Failure::Network(_) => "The server does not answer".to_string(),
                Failure::Refused(why) => format!("Cannot sign in: {why}"),
            };
            memory.problems.insert("connection".to_string(), text.clone());
            ServerHealth {
                at: chrono::Utc::now().to_rfc3339(),
                error: Some(failure.text().to_string()),
                problems: vec![text],
                ..Default::default()
            }
        }
    };
    let news = memory.tracker.news(&memory.problems);
    (health, news)
}

/// CPU and memory of the containers, over the connection that the look kept.
async fn container_usage(monitor: &ServerMonitor, server: &Server) -> Vec<InstanceUsage> {
    // Taken out while it is used, so that a look at another server does not wait for this one.
    let Some(session) = monitor.sessions.lock().await.remove(&server.id) else { return Vec::new() };
    match tokio::time::timeout(ANSWER_WITHIN, session.execute_full(&stats_command())).await {
        Ok(Ok(output)) => {
            monitor.sessions.lock().await.insert(server.id.clone(), session);
            parse_stats(&output.stdout, &[])
        }
        _ => Vec::new(),
    }
}

pub async fn watch(app: AppHandle, pool: DbPool, monitor: SharedServerMonitor) {
    let mut memories: HashMap<String, Memory> = HashMap::new();
    let mut offline = Tracker::default();
    let mut cleaned = Instant::now();
    let mut measured: Option<Instant> = None;
    history::forget_old(&pool).await;
    container_history::forget_old(&pool).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    loop {
        let servers = sqlx::query_as::<_, Server>("SELECT * FROM servers WHERE monitored = 1")
            .fetch_all(&pool)
            .await
            .unwrap_or_default();
        let known = |id: &String| servers.iter().any(|s| &s.id == id);
        memories.retain(|id, _| known(id));
        monitor.sessions.lock().await.retain(|id, _| known(id));
        monitor.health.lock().await.retain(|id, _| known(id));

        let mut here = Vec::new();
        for server in servers.iter().cloned() {
            if monitor.is_away(&server.id).await {
                monitor.sessions.lock().await.remove(&server.id);
                monitor.health.lock().await.insert(server.id, restarting());
            } else {
                here.push(server);
            }
        }

        let measure = measured.is_none_or(|at| at.elapsed().as_secs() as i64 >= container_history::EVERY_SECONDS);
        if measure {
            measured = Some(Instant::now());
        }
        let seen: Vec<(Server, Result<String, Failure>)> = futures::stream::iter(here)
            .map(|server| {
                let (monitor, pool) = (monitor.clone(), pool.clone());
                async move {
                    let seen = look(&monitor, &server).await;
                    if measure && seen.is_ok() {
                        container_history::record(&pool, &server.id, &container_usage(&monitor, &server).await).await;
                    }
                    (server, seen)
                }
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;

        // Every server at once is this computer's connection, not the servers.
        let no_network = seen.len() > 1 && seen.iter().all(|(_, s)| matches!(s, Err(Failure::Network(_))));
        let mut wrong = BTreeMap::new();
        if no_network {
            wrong.insert(
                "offline".to_string(),
                "None of your servers answers. Check this computer's connection.".to_string(),
            );
        }
        for text in offline.news(&wrong) {
            notify::send(&app, "No connection", &text);
        }

        for (server, seen) in &seen {
            // Its restart began during the look.
            if monitor.is_away(&server.id).await {
                monitor.health.lock().await.insert(server.id.clone(), restarting());
                continue;
            }
            if monitor.is_told(&server.id, seen.is_ok()).await {
                memories.remove(&server.id);
            }
            let health = if no_network {
                let error = seen.as_ref().err().map(|e| e.text().to_string());
                ServerHealth {
                    at: chrono::Utc::now().to_rfc3339(),
                    error,
                    problems: vec!["The server does not answer".to_string()],
                    ..Default::default()
                }
            } else {
                let limits = limits::of(&pool, Owner::Server, &server.id).await;
                let (health, news) = after_look(memories.entry(server.id.clone()).or_default(), server, &limits, seen);
                for text in news {
                    notify::send(&app, &format!("{}: server in trouble", server.name), &text);
                }
                health
            };
            if let Some(host) = &health.host {
                history::record(&pool, &server.id, host).await;
            }
            monitor.health.lock().await.insert(server.id.clone(), health);
        }
        if cleaned.elapsed() > CLEAN_EVERY {
            history::forget_old(&pool).await;
            container_history::forget_old(&pool).await;
            cleaned = Instant::now();
        }
        let _ = app.emit("server-health", monitor.health().await);
        tray::refresh(&app).await;

        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = monitor.wake.notified() => {}
        }
    }
}

/// By server id. A server that is not watched, or not looked at yet, is not in it.
#[tauri::command]
pub async fn server_health(monitor: State<'_, SharedServerMonitor>) -> CmdResult<HashMap<String, ServerHealth>> {
    Ok(monitor.health().await)
}

#[tauri::command]
pub async fn set_server_monitored(
    pool: State<'_, DbPool>,
    monitor: State<'_, SharedServerMonitor>,
    server_id: String,
    monitored: bool,
) -> CmdResult<()> {
    sqlx::query("UPDATE servers SET monitored = ? WHERE id = ?")
        .bind(monitored)
        .bind(&server_id)
        .execute(pool.inner())
        .await
        .map_err(map_err)?;
    monitor.look_again(&server_id).await;
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn look_command() -> String {
        command()
    }

    pub fn read_problems(output: &str) -> (ServerHealth, BTreeMap<String, String>) {
        read("test", output, |host| usage_problems(host, &Limits::default(), &BTreeMap::new(), &mut BTreeMap::new()))
    }

    fn output(disk_used: u32, containers: &str) -> String {
        format!("4\n0.5 0 0 1/1 1\n8000\n6000\n/dev/sda1 100 {disk_used} 60 40% /\ncpu 1 0 1 8\ncpu 2 0 2 9\n{CONTAINERS}\n{containers}")
    }

    fn server() -> Server {
        Server {
            id: "s".into(),
            name: "web".into(),
            host: "h".into(),
            port: 22,
            username: "u".into(),
            auth_type: "key".into(),
            ssh_key_encrypted: None,
            password_encrypted: None,
            monitored: true,
            jump_server_id: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn only_containers_in_trouble_are_problems() {
        let (health, problems) = read_problems(&output(
            40,
            "ok\n/web\talways\trunning\t0\thealthy\n/job\tno\texited\t0\t\n/stopped\tno\texited\t143\t\n\
             /crashed\tno\texited\t1\t\n/db\tunless-stopped\texited\t0\t\n/loop\talways\trestarting\t1\t\n/api\tno\trunning\t0\tunhealthy\n",
        ));
        assert_eq!(health.containers, Some(7));
        assert_eq!(
            problems.values().cloned().collect::<Vec<_>>(),
            vec!["api is unhealthy", "crashed stopped (exit code 1)", "db stopped (exit code 0)", "loop keeps restarting"]
        );
    }

    #[test]
    fn a_server_without_docker_is_fine() {
        let (health, problems) = read_problems(&output(40, ""));
        assert_eq!(health.containers, None);
        assert!(problems.is_empty());
        assert_eq!(read_problems(&output(40, "ok\n")).0.containers, Some(0));
    }

    #[test]
    fn a_full_disk_is_told_once_while_it_moves_around_the_limit() {
        let mut memory = Memory::default();
        let mut told = Vec::new();
        for used in [50, 91, 92, 89, 91, 88, 90] {
            told.extend(after_look(&mut memory, &server(), &Limits::default(), &Ok(output(used, ""))).1);
        }
        assert_eq!(told, vec!["Disk is 92% full"]);
        assert!(after_look(&mut memory, &server(), &Limits::default(), &Ok(output(80, ""))).0.problems.is_empty());
    }

    #[tokio::test]
    async fn a_restart_that_was_asked_for_is_told_once() {
        let monitor = ServerMonitor::default();
        let ids = ["jump".to_string(), "behind".to_string()];
        monitor.expect_away(&ids, Duration::from_secs(60)).await;
        assert!(monitor.is_away("jump").await && monitor.is_away("behind").await && !monitor.is_away("other").await);
        monitor.away_is_over("jump", &ids, true).await;
        assert!(!monitor.is_away("jump").await && !monitor.is_away("behind").await);
        // Gone again after it came back: that is news. Containers that stayed down are not.
        assert!(!monitor.is_told("jump", false).await && monitor.is_told("jump", true).await && !monitor.is_told("jump", true).await);
        assert!(!monitor.is_told("behind", true).await);

        monitor.away_is_over("jump", &ids, false).await;
        assert!(monitor.is_told("jump", false).await && !monitor.is_told("jump", false).await);

        // An app that lost sight of the restart looks again by itself.
        monitor.expect_away(&ids, Duration::ZERO).await;
        assert!(!monitor.is_away("jump").await);
    }

    #[test]
    fn own_limits_count_and_a_short_peak_does_not() {
        let host = |cpu, disk| NodeUsage {
            cpu_m: Some(cpu),
            cpu_capacity_m: Some(100),
            disk_used: Some(disk),
            disk_capacity: Some(100),
            ..Default::default()
        };
        let limits = Limits { cpu: Some(80.0), memory: Some(10.0), disk: None };
        let (mut before, mut busy) = (BTreeMap::new(), BTreeMap::new());
        let mut told = Vec::new();
        for cpu in [90, 90, 20, 90, 90, 90, 90, 90, 78, 70] {
            before = usage_problems(&host(cpu, 99), &limits, &before, &mut busy);
            told.push(before.len());
        }
        assert_eq!(told, vec![0, 0, 0, 0, 0, 0, 0, 1, 1, 0]);
    }

    #[test]
    fn an_outage_does_not_tell_older_problems_again() {
        let mut memory = Memory::default();
        let down = || Err(Failure::Network("timed out".into()));
        let mut told = Vec::new();
        for seen in [Ok(output(95, "")), down(), down(), down(), Ok(output(95, "")), Ok(output(95, ""))] {
            told.extend(after_look(&mut memory, &server(), &Limits::default(), &seen).1);
        }
        // The disk was already full at the first look, and stays known through the outage.
        assert_eq!(told, vec!["The server does not answer"]);
    }
}
