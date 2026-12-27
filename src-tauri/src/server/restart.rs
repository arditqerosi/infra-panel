//! Restarts a server and looks after it: what will not come back by itself is said before, and
//! that it really restarted, and what runs again, is checked after.

use crate::audit;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::notify;
use crate::server::model::Server;
use crate::server::monitor::SharedServerMonitor;
use crate::server::service;
use crate::server::upkeep::{self, as_root, in_the_way, with_root, AtBoot, Docker, DOCKER, HOLDER, SECTION};
use crate::ssh::{shell_quote, SshSession};
use serde::Serialize;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

const ANSWER_WITHIN: Duration = Duration::from_secs(60);
const CONNECT_WITHIN: Duration = Duration::from_secs(15);
/// Refused sign-ins in a row: servers block an address that keeps failing.
const REFUSALS: u32 = 6;

/// How a restart is done and proven. Tests put in what a container can do.
pub(crate) struct Machine {
    /// Shell script, run as root.
    pub restart: String,
    /// A file whose content is new at each start of the system.
    pub boot_id: String,
    pub look_every: Duration,
    pub give_up: Duration,
    /// For Docker and the containers, once the server answers again.
    pub containers_within: Duration,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            restart: "if [ -d /run/systemd/system ]; then systemctl reboot; else reboot || shutdown -r now; fi".to_string(),
            boot_id: "/proc/sys/kernel/random/boot_id".to_string(),
            look_every: Duration::from_secs(5),
            give_up: Duration::from_secs(10 * 60),
            containers_within: Duration::from_secs(3 * 60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestartPlan {
    pub docker: Option<Docker>,
    /// Servers that are reached through this one.
    pub servers_behind: Vec<String>,
    /// Clusters that are reached through this one.
    pub clusters_behind: Vec<String>,
    /// Why it cannot be done now.
    pub refused: Option<String>,
    #[serde(skip)]
    boot_id: String,
}

fn plan_script(machine: &Machine) -> String {
    format!("{HOLDER}\nholder\necho '{SECTION}'\ncat {}\necho '{SECTION}'\n{DOCKER}", shell_quote(&machine.boot_id))
}

/// What the server says. What the app knows comes from `known`.
pub(crate) async fn plan(session: &SshSession, server: &Server, machine: &Machine) -> Result<RestartPlan, String> {
    let output = with_root(session, server, &plan_script(machine), ANSWER_WITHIN).await?;
    let mut parts = output.stdout.split(SECTION);
    let mut next = || parts.next().unwrap_or_default().trim_matches('\n');
    let holder = next().trim();
    let boot_id = next().trim().to_string();
    if boot_id.is_empty() {
        return Err("The server does not say when it was started, so a restart could not be proven.".to_string());
    }
    let refused = (!holder.is_empty()).then(|| {
        format!("Packages are being installed on this server by {}. A restart now could leave it broken. Try again when that has ended.", upkeep::program(holder))
    });
    Ok(RestartPlan { docker: upkeep::read_docker(next()), servers_behind: Vec::new(), clusters_behind: Vec::new(), refused, boot_id })
}

async fn clusters_behind(pool: &DbPool, server_id: &str) -> Result<Vec<String>, String> {
    sqlx::query_scalar("SELECT name FROM clusters WHERE server_id = ? ORDER BY name").bind(server_id).fetch_all(pool).await.map_err(map_err)
}

/// Every server that is reached through this one, also through another in between.
async fn all_behind(pool: &DbPool, server_id: &str) -> Result<Vec<Server>, String> {
    let mut found: Vec<Server> = service::behind(pool, server_id).await?;
    let mut next = 0;
    while next < found.len() {
        for server in service::behind(pool, &found[next].id.clone()).await? {
            if server.id != server_id && found.iter().all(|known| known.id != server.id) {
                found.push(server);
            }
        }
        next += 1;
    }
    Ok(found)
}

async fn full_plan(pool: &DbPool, session: &SshSession, server: &Server) -> Result<RestartPlan, String> {
    let mut plan = plan(session, server, &Machine::default()).await?;
    plan.servers_behind = all_behind(pool, &server.id).await?.into_iter().map(|s| s.name).collect();
    plan.clusters_behind = clusters_behind(pool, &server.id).await?;
    if let Some(why) = in_the_way(pool, &server.id).await? {
        plan.refused = Some(why);
    }
    Ok(plan)
}

#[derive(Debug, PartialEq)]
pub(crate) enum Answer {
    Nothing,
    Refused(String),
    BootId(String),
}

/// Waits until the server answers with another boot id than before.
async fn wait_back<F, Fut>(before: &str, machine: &Machine, mut ask: F) -> Result<(), String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Answer>,
{
    let started = Instant::now();
    let mut refused = 0;
    loop {
        tokio::time::sleep(machine.look_every).await;
        let answer = ask().await;
        let same = match answer {
            Answer::BootId(id) if id != before => return Ok(()),
            Answer::BootId(_) => true,
            Answer::Nothing => false,
            Answer::Refused(why) => {
                refused += 1;
                if refused >= REFUSALS {
                    return Err(format!("The server answers again, but it does not let the app sign in: {why}"));
                }
                // While it starts, a server refuses everybody but root.
                tokio::time::sleep(machine.look_every * 5).await;
                continue;
            }
        };
        refused = 0;
        // Services get some time to stop, but not without end.
        if same && started.elapsed() > machine.give_up / 2 {
            return Err("The server still runs as before: it did not restart. Something on it may hold the restart up.".to_string());
        }
        if started.elapsed() > machine.give_up {
            return Err(format!(
                "The server has not come back within {} minutes. It may still be starting, for example while it checks its disks. If it stays away, only the console of its provider helps.",
                machine.give_up.as_secs().div_ceil(60)
            ));
        }
    }
}

async fn connect(server: &Server) -> Result<SshSession, Answer> {
    match tokio::time::timeout(CONNECT_WITHIN, service::ssh_session_long_lived(server)).await {
        Ok(Ok(session)) => Ok(session),
        Ok(Err(e)) if e.contains("Authentication failed") || e.contains("host key") => Err(Answer::Refused(e)),
        _ => Err(Answer::Nothing),
    }
}

async fn ask_boot_id(server: &Server, machine: &Machine) -> Answer {
    let session = match connect(server).await {
        Ok(session) => session,
        Err(answer) => return answer,
    };
    match tokio::time::timeout(CONNECT_WITHIN, session.execute_full(&format!("cat {}", shell_quote(&machine.boot_id)))).await {
        Ok(Ok(output)) if !output.stdout.trim().is_empty() => Answer::BootId(output.stdout.trim().to_string()),
        _ => Answer::Nothing,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Missing {
    pub name: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Containers {
    pub back: Vec<String>,
    pub missing: Vec<Missing>,
}

fn compare(before: &Docker, now: Option<&Docker>) -> Containers {
    let mut containers = Containers::default();
    for container in &before.running {
        if now.is_some_and(|now| now.running.iter().any(|c| c.name == container.name)) {
            containers.back.push(container.name.clone());
            continue;
        }
        let why = if now.is_none() {
            "Docker does not run".to_string()
        } else if container.comes_back {
            "it did not come up: look at its logs".to_string()
        } else {
            format!("its restart policy is {}: start it by hand", container.policy)
        };
        containers.missing.push(Missing { name: container.name.clone(), why });
    }
    containers
}

/// Waits for the containers that Docker starts by itself.
async fn look_at_containers(server: &Server, before: &Docker, machine: &Machine) -> Containers {
    let started = Instant::now();
    loop {
        let now = match connect(server).await {
            Ok(session) => with_root(&session, server, DOCKER, ANSWER_WITHIN).await.ok().and_then(|output| upkeep::read_docker(&output.stdout)),
            Err(_) => None,
        };
        let containers = compare(before, now.as_ref());
        let expected = |name: &str| before.running.iter().any(|c| c.name == name && c.comes_back);
        let wait = before.at_boot != AtBoot::No && (now.is_none() || containers.missing.iter().any(|m| expected(&m.name)));
        if !wait || started.elapsed() > machine.containers_within {
            return containers;
        }
        tokio::time::sleep(machine.look_every).await;
    }
}

/// Restarts, waits, and compares. `say` gets the step it is at.
pub(crate) async fn restart(session: SshSession, server: &Server, plan: &RestartPlan, machine: &Machine, mut say: impl FnMut(&str)) -> Result<Containers, String> {
    say("Restarting");
    // The connection may end before the answer: that is what was asked for.
    match as_root(&session, server, &machine.restart, Duration::from_secs(20)).await {
        Ok(output) if output.status != 0 => return Err(format!("The server refused to restart: {}", output.stderr.trim())),
        Err(e) if e.starts_with("This needs root") => return Err(e),
        _ => {}
    }
    drop(session);
    say("Waiting for the server to come back");
    wait_back(&plan.boot_id, machine, || ask_boot_id(server, machine)).await?;
    let Some(docker) = &plan.docker else { return Ok(Containers::default()) };
    say("The server restarted. Waiting for its containers");
    Ok(look_at_containers(server, docker, machine).await)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Success,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestartRun {
    pub server_id: String,
    pub status: Status,
    /// The step it is at, or how it ended.
    pub text: String,
    pub containers: Containers,
}

fn runs() -> &'static Mutex<HashMap<String, RestartRun>> {
    static RUNS: OnceLock<Mutex<HashMap<String, RestartRun>>> = OnceLock::new();
    RUNS.get_or_init(Default::default)
}

fn known_run(server_id: &str) -> Option<RestartRun> {
    runs().lock().ok()?.get(server_id).cloned()
}

pub(super) fn is_running(server_id: &str) -> bool {
    known_run(server_id).is_some_and(|run| run.status == Status::Running)
}

fn claim(server_id: &str) -> bool {
    let Ok(mut runs) = runs().lock() else { return false };
    if runs.get(server_id).is_some_and(|run| run.status == Status::Running) {
        return false;
    }
    let run = RestartRun { server_id: server_id.to_string(), status: Status::Running, text: "Looking at the server".to_string(), containers: Containers::default() };
    runs.insert(server_id.to_string(), run);
    true
}

fn release(server_id: &str) {
    if let Ok(mut runs) = runs().lock() {
        runs.remove(server_id);
    }
}

fn show(app: &AppHandle, run: RestartRun) {
    let _ = app.emit("server-restart", run.clone());
    if let Ok(mut runs) = runs().lock() {
        runs.insert(run.server_id.clone(), run);
    }
}

fn summary(containers: &Containers) -> String {
    if containers.missing.is_empty() {
        return match containers.back.len() {
            0 => "The server restarted.".to_string(),
            1 => "The server restarted, and its container runs again.".to_string(),
            count => format!("The server restarted, and its {count} containers run again."),
        };
    }
    let names: Vec<&str> = containers.missing.iter().map(|m| m.name.as_str()).collect();
    format!("The server restarted. These containers do not run: {}.", names.join(", "))
}

#[tauri::command]
pub async fn plan_restart(pool: State<'_, DbPool>, server_id: String) -> CmdResult<RestartPlan> {
    let server = service::find(pool.inner(), &server_id).await?;
    let mut plan = full_plan(pool.inner(), &service::ssh_session_long_lived(&server).await?, &server).await?;
    if let Some(what) = upkeep::doing(&server_id) {
        plan.refused = Some(format!("{what}."));
    }
    Ok(plan)
}

/// Looks once more: a deploy may have started since the plan was shown.
async fn begin(pool: &DbPool, server: &Server) -> Result<(SshSession, RestartPlan), String> {
    let session = service::ssh_session_long_lived(server).await?;
    let plan = full_plan(pool, &session, server).await?;
    match &plan.refused {
        Some(why) => Err(why.clone()),
        None => Ok((session, plan)),
    }
}

/// `name` is what the person typed to confirm.
#[tauri::command]
pub async fn restart_server(app: AppHandle, pool: State<'_, DbPool>, monitor: State<'_, SharedServerMonitor>, server_id: String, name: String) -> CmdResult<()> {
    let server = service::find(pool.inner(), &server_id).await?;
    if name.trim() != server.name.trim() {
        return Err(format!("Type the name of the server, {}, to confirm", server.name));
    }
    if let Some(what) = upkeep::doing(&server_id) {
        return Err(what.to_string());
    }
    if !claim(&server_id) {
        return Err("This server is already being restarted".to_string());
    }
    let behind = all_behind(pool.inner(), &server_id).await.unwrap_or_default();
    let (session, plan) = match begin(pool.inner(), &server).await {
        Ok(ready) => ready,
        Err(e) => {
            release(&server_id);
            audit::record(pool.inner(), "server", &server_id, "restart-server", &server.name, None, &Err::<(), _>(e.clone())).await;
            return Err(e);
        }
    };
    let (pool, monitor) = (pool.inner().clone(), monitor.inner().clone());
    tauri::async_runtime::spawn(async move {
        let machine = Machine::default();
        let away: Vec<String> = std::iter::once(server.id.clone()).chain(behind.into_iter().map(|s| s.id)).collect();
        // Longer than all the waiting, and only for the case that this never gets to its end.
        monitor.expect_away(&away, machine.give_up * 2 + machine.containers_within).await;
        let step = |text: &str| show(&app, RestartRun { server_id: server.id.clone(), status: Status::Running, text: text.to_string(), containers: Containers::default() });
        let result = restart(session, &server, &plan, &machine, step).await;
        monitor.away_is_over(&server.id, &away, result.is_ok()).await;

        let text = result.as_ref().map_or_else(Clone::clone, summary);
        audit::record(&pool, "server", &server.id, "restart-server", &server.name, result.is_ok().then(|| text.clone()), &result).await;
        let title = format!("{}: {}", server.name, if result.is_ok() { "restarted" } else { "trouble with the restart" });
        notify::send(&app, &title, &text);
        let status = if result.is_ok() { Status::Success } else { Status::Failed };
        show(&app, RestartRun { server_id: server.id.clone(), status, text, containers: result.unwrap_or_default() });
    });
    Ok(())
}

/// The restart that goes on, or the last one since the app was opened.
#[tauri::command]
pub async fn restart_run(server_id: String) -> CmdResult<Option<RestartRun>> {
    Ok(known_run(&server_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::upkeep::RunningContainer;

    fn quick() -> Machine {
        Machine { look_every: Duration::from_millis(1), give_up: Duration::from_millis(60), ..Machine::default() }
    }

    async fn after(answers: Vec<Answer>, last: fn() -> Answer) -> Result<(), String> {
        let mut answers = answers.into_iter();
        wait_back("old", &quick(), || {
            let answer = answers.next().unwrap_or_else(last);
            async move { answer }
        })
        .await
    }

    #[tokio::test]
    async fn only_another_boot_id_proves_a_restart() {
        let id = |id: &str| Answer::BootId(id.to_string());
        assert_eq!(after(vec![id("old"), Answer::Nothing, Answer::Refused("booting".into()), id("new")], || Answer::Nothing).await, Ok(()));
        assert!(after(vec![], || Answer::BootId("old".into())).await.unwrap_err().contains("did not restart"));
        assert!(after(vec![id("old")], || Answer::Nothing).await.unwrap_err().contains("has not come back"));
        let locked_out = after(vec![Answer::Nothing], || Answer::Refused("Authentication failed".into())).await.unwrap_err();
        assert!(locked_out.contains("does not let the app sign in: Authentication failed"), "{locked_out}");
    }

    #[test]
    fn says_what_does_not_run_and_why() {
        let container = |name: &str, policy: &str, comes_back| RunningContainer { name: name.into(), policy: policy.into(), comes_back };
        let docker = |running| Docker { at_boot: AtBoot::Yes, running, starts: vec![] };
        let before = docker(vec![container("db", "always", true), container("tool", "no", false), container("web", "always", true)]);
        let found = compare(&before, Some(&docker(vec![container("web", "always", true)])));
        assert_eq!(found.back, ["web"]);
        assert!(found.missing[0].why.contains("logs") && found.missing[1].why.contains("policy is no"));
        assert_eq!(summary(&found), "The server restarted. These containers do not run: db, tool.");
        assert_eq!(compare(&before, None).missing.len(), 3);
    }

    #[tokio::test]
    async fn everything_behind_a_jump_server_goes_with_it() {
        let pool = crate::live_tests::pool().await;
        for (id, jump) in [("a", None), ("b", Some("a")), ("c", Some("b")), ("d", None)] {
            sqlx::query("INSERT INTO servers (id, name, host, username, jump_server_id, created_at) VALUES (?1, ?1, 'h', 'u', ?2, '')")
                .bind(id)
                .bind(jump)
                .execute(&pool)
                .await
                .unwrap();
        }
        let names = |servers: Vec<Server>| servers.into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(all_behind(&pool, "a").await.unwrap()), ["b", "c"]);
        assert!(names(all_behind(&pool, "c").await.unwrap()).is_empty());
    }
}
