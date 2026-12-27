//! Installs the waiting updates of a Debian or Ubuntu server. The installation runs detached on
//! the server and writes a log there: a lost connection or a closed app must never leave a
//! half-installed package behind. The app only follows the log.

use crate::audit;
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::notify;
use crate::server::model::Server;
use crate::server::service;
use crate::server::upkeep::{self, as_root, in_the_way, with_root, Docker, DOCKER, HOLDER, SECTION};
use crate::ssh::{shell_quote, SshSession};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

/// Only root can write there, so no other user can put a script or a link in it.
const FOLDER: &str = "/var/lib/deployment-app/updates";
const LOG_BYTES: usize = 100_000;
const LOOK_EVERY: Duration = Duration::from_secs(2);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// `apt-get update` asks every package source.
const PLAN_WITHIN: Duration = Duration::from_secs(300);
const GIVE_UP: Duration = Duration::from_secs(30 * 60);
/// Looks, 10 s apart, at a lock that another program holds.
pub(crate) const WAIT_FOR_LOCK: u32 = 60;

/// `upgrade` never removes a package. What cannot be updated without that is held back.
const APT: &str = r#"export DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a UCF_FORCE_CONFFOLD=1 APT_LISTCHANGES_FRONTEND=none LC_ALL=C PATH="$PATH:/usr/local/sbin:/usr/sbin:/sbin"
apt() { apt-get -q -y --with-new-pkgs --no-remove -o Dpkg::Use-Pty=0 -o DPkg::Lock::Timeout=120 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$@"; }
half() { dpkg-query -W -f '${db:Status-Status} ${Package}\n' | awk '$1 != "installed" && $1 != "config-files" && $1 != "not-installed" { print $2 }'; }"#;

/// Shell function: says what is too full for the waiting updates. It knows the size of the
/// downloads; unpacked they take about three times that.
const SHORT: &str = r#"short() {
  need=$(apt -qq --print-uris -o Debug::NoLocking=true upgrade 2>/dev/null | awk '$1 ~ /^.[a-z]+:/ { sum += $3 } END { printf "%d", (sum + 1048575) / 1048576 }')
  [ "${need:-0}" -gt 0 ] || return 1
  free() { df -Pm "$1" 2>/dev/null | awk 'NR == 2 { print $4 }'; }
  least() { have=$(free "$1"); [ -z "$have" ] || [ "$have" -ge "$2" ] || { echo "$1 has $have MB free, and the updates need about $2 MB there."; full=yes; }; }
  full=
  least /var/cache/apt/archives $((need + 50))
  least /usr $((need * 3 + 100))
  apt -s -o Debug::NoLocking=true upgrade 2>/dev/null | grep -q '^Inst linux-image' && least /boot 150
  [ -n "$full" ]
}"#;

/// Runs on the server. The result is the name of an empty file: that still works on a full disk.
fn run_script(wait: u32) -> String {
    format!(
        r#"{APT}
{HOLDER}
{SHORT}
cd {FOLDER} || exit 1
echo $$ > pid
end() {{ : > "result-$1"; exit 0; }}
left={wait}
while who=$(holder); do
  [ "$left" -gt 0 ] || {{ echo "$who still installs packages."; end locked; }}
  [ $((left % 6)) != 0 ] || echo "Waiting: $who installs packages at the moment."
  left=$((left - 1)); sleep 10
done
if [ -n "$(half)" ] || [ -n "$(ls /var/lib/dpkg/updates 2>/dev/null)" ]; then
  echo 'An earlier installation stopped halfway. Finishing it first...'
  dpkg --force-confdef --force-confold --configure -a || end half
fi
short && end space
apt upgrade && end ok
grep -q 'No space left on device\|enough free space' log && end space
grep -q 'Could not get lock\|Unable to acquire\|Unable to lock' log && end locked
[ -z "$(half)" ] || end half
grep -q 'Failed to fetch\|Unable to fetch' log && end download
end failed
"#
    )
}

/// Shell function: is the script of a run alive? The number alone may belong to another program.
const ALIVE: &str = r#"alive() { pid=$(cat pid 2>/dev/null) && [ -n "$pid" ] && tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null | grep -q 'deployment-app/updates/run.sh'; }"#;

/// `setsid` takes the run out of the connection. The scope takes it out of the sign-in session,
/// which some servers end with everything in it. Not a service: needrestart restarts services.
fn start_script(id: &str, wait: u32) -> String {
    format!(
        r#"umask 077; mkdir -p {FOLDER} && cd {FOLDER} || exit 1
{ALIVE}
exec 9> lock; ! command -v flock >/dev/null 2>&1 || flock 9
alive && {{ echo busy; exit 0; }}
rm -f pid log result-*
printf %s {id} > id && printf %s {script} > run.sh || exit 1
: > log
# What the packages create must be readable as usual.
umask 022
if [ -d /run/systemd/system ] && systemd-run --scope --quiet true >/dev/null 2>&1; then
  setsid systemd-run --scope --quiet --description 'Updates installed by Deployment' sh {FOLDER}/run.sh < /dev/null >> log 2>&1 9>&- &
else
  setsid sh {FOLDER}/run.sh < /dev/null >> log 2>&1 9>&- &
fi
for _ in 1 2 3 4 5 6 7 8 9 10; do
  [ -s pid ] && {{ echo started; exit 0; }}
  sleep 1
done
cat log >&2; exit 1"#,
        id = shell_quote(id),
        script = shell_quote(&run_script(wait)),
    )
}

fn look_script() -> String {
    format!(
        r#"cd {FOLDER} 2>/dev/null || exit 0
{ALIVE}
cat id; echo
if alive; then echo running; else ls | sed -n 's/^result-//p' | grep . || echo cut; fi
echo '{SECTION}'
tail -c {LOG_BYTES} log"#
    )
}

fn plan_script() -> String {
    let root = format!(
        r#"command -v apt-get >/dev/null 2>&1 || {{ for m in dnf yum zypper apk pacman; do command -v $m && break; done; exit 3; }}
{APT}
{HOLDER}
{SHORT}
if holder; then :; else apt-get -q update 2>&1 | grep '^[EW]:' >&2; fi
echo '{SECTION}'
half
echo '{SECTION}'
apt -s -o Debug::NoLocking=true upgrade 2>&1 || echo 'E: failed'
echo '{SECTION}'
short
exit 0"#
    );
    format!("root sh -c {} || exit $?\necho '{SECTION}'\n{DOCKER}", shell_quote(&root))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Package {
    pub name: String,
    /// `None` = it is new on the server: an update needs it.
    pub from: Option<String>,
    pub to: String,
    pub security: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdatesPlan {
    pub packages: Vec<Package>,
    /// They would need another package removed, or somebody holds them.
    pub held_back: Vec<String>,
    /// The program that installs packages at this moment.
    pub waits_for: Option<String>,
    /// Packages of an earlier installation that stopped halfway.
    pub half_installed: Vec<String>,
    /// What is too full.
    pub no_space: Option<String>,
    /// The lists of packages could not all be read.
    pub warning: Option<String>,
    /// Docker itself is among the updates: its containers stop with it.
    pub docker: Option<Docker>,
    /// Why it cannot start now.
    pub refused: Option<String>,
}

fn is_docker(package: &str) -> bool {
    matches!(package, "docker-ce" | "docker.io" | "containerd.io" | "containerd" | "moby-engine" | "moby-containerd")
}

fn package(line: &str) -> Option<Package> {
    let (name, rest) = line.strip_prefix("Inst ")?.split_once(' ')?;
    let (from, rest) = match rest.strip_prefix('[') {
        Some(rest) => rest.split_once("] ").map(|(from, rest)| (Some(from.to_string()), rest))?,
        None => (None, rest),
    };
    let to = rest.strip_prefix('(')?.split_whitespace().next()?.trim_end_matches(')').to_string();
    Some(Package { name: name.to_string(), from, to, security: rest.contains("-security") || rest.contains("Security") })
}

/// The packages under the headings that say why they stay as they are.
fn held_back(simulated: &str) -> Vec<String> {
    let mut held = Vec::new();
    let mut under = false;
    for line in simulated.lines() {
        if line.starts_with(' ') {
            if under {
                held.extend(line.split_whitespace().map(str::to_string));
            }
        } else {
            under = line.contains("kept back") || line.contains("deferred due to phasing");
        }
    }
    held
}

fn read_plan(output: &str, errors: &str) -> Result<UpdatesPlan, String> {
    let mut parts = output.split(SECTION);
    let mut next = || parts.next().unwrap_or_default().trim_matches('\n');
    let waits_for = Some(next().trim()).filter(|name| !name.is_empty()).map(upkeep::program);
    let half_installed: Vec<String> = next().lines().map(str::to_string).collect();
    let simulated = next();
    let packages: Vec<Package> = simulated.lines().filter_map(package).collect();
    let broken: Vec<&str> = simulated.lines().filter(|line| line.starts_with("E: ") && *line != "E: failed").collect();
    // A half-installed package can be the reason, and finishing it comes first anyway.
    if simulated.lines().any(|line| line == "E: failed") && half_installed.is_empty() && !simulated.contains("dpkg was interrupted") {
        return Err(format!("apt cannot work out the updates of this server:\n{}", broken.join("\n")));
    }
    let no_space = Some(next().to_string()).filter(|text| !text.is_empty());
    let docker = upkeep::read_docker(next()).filter(|_| packages.iter().any(|p| is_docker(&p.name)));
    let warning = Some(errors.trim().to_string()).filter(|text| !text.is_empty());
    Ok(UpdatesPlan { held_back: held_back(simulated), packages, waits_for, half_installed, no_space, warning, docker, refused: None })
}

/// Asks the package sources first, so that the plan names what will be installed.
pub(crate) async fn plan(session: &SshSession, server: &Server) -> Result<UpdatesPlan, String> {
    let output = with_root(session, server, &plan_script(), PLAN_WITHIN).await?;
    match output.status {
        0 => read_plan(&output.stdout, &output.stderr),
        3 => {
            let manager = output.stdout.trim().rsplit('/').next().filter(|name| !name.is_empty()).map(|name| format!(" It uses {name}.")).unwrap_or_default();
            Err(format!("The app installs updates on Debian and Ubuntu only, and this server is neither.{manager} Install them in the terminal."))
        }
        _ => Err(output.stderr.trim().to_string()),
    }
}

/// Returns once the installation runs on the server by itself.
pub(crate) async fn start(session: &SshSession, server: &Server, id: &str, wait: u32) -> Result<(), String> {
    let output = as_root(session, server, &start_script(id, wait), ANSWER_WITHIN).await?;
    match (output.status, output.stdout.trim()) {
        (0, "busy") => Err("Updates are already being installed on this server".to_string()),
        (0, _) => Ok(()),
        _ => Err(format!("The installation could not be started: {}", output.stderr.trim())),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Seen {
    pub id: String,
    /// `None` = it still runs.
    pub result: Option<String>,
    pub log: String,
}

pub(crate) async fn look(session: &SshSession, server: &Server) -> Result<Option<Seen>, String> {
    let output = as_root(session, server, &look_script(), ANSWER_WITHIN).await?;
    if output.status != 0 {
        return Err(output.stderr.trim().to_string());
    }
    let Some((head, log)) = output.stdout.split_once(SECTION) else { return Ok(None) };
    let mut head = head.lines();
    let (Some(id), Some(state)) = (head.next(), head.next()) else { return Ok(None) };
    let result = (state != "running").then(|| state.to_string());
    Ok(Some(Seen { id: id.to_string(), result, log: log.trim_start_matches('\n').replace('\r', "") }))
}

fn why(result: &str) -> String {
    match result {
        "locked" => "Another program was installing packages on this server the whole time, probably its automatic updates. Nothing was installed. Try again later.",
        "space" => "There is too little free space on the server. The log says where. Free some, then install again.",
        "half" => "A package could not be set up, so the installation stopped halfway. The log names the package and the reason. Solve that, then press Install updates again: it finishes what was left first.",
        "download" => "Some packages could not be downloaded. Check the server's connection and its package sources, then try again.",
        "cut" => "The installation was cut off, for example because the server was restarted. Press Install updates again: it finishes what was left first.",
        _ => "apt stopped with an error. The end of the log says why.",
    }
    .to_string()
}

/// Looks for updates again: what is still there must be said, not guessed from "ok".
async fn check_again(session: &SshSession, server: &Server) -> Result<String, String> {
    let left = plan(session, server).await.map_err(|e| format!("The updates were installed, but the check after it failed: {e}"))?;
    if !left.half_installed.is_empty() {
        return Err(format!("apt ended, but these packages are not set up: {}", left.half_installed.join(", ")));
    }
    let mut text = match left.packages.len() {
        0 => "The updates are installed.".to_string(),
        count => format!("The updates are installed. {count} newer ones came in meanwhile."),
    };
    if !left.held_back.is_empty() {
        text.push_str(&format!(" Held back: {}.", left.held_back.join(", ")));
    }
    Ok(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Success,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdatesRun {
    pub server_id: String,
    pub status: Status,
    pub log: String,
    /// How it ended, or what is wrong with the connection while it runs.
    pub message: Option<String>,
}

pub(crate) enum End {
    Finished(Result<String, String>),
    /// It may still run: it is looked for again when the screen is opened.
    OutOfSight(String),
}

/// Follows a run until it ends, over a new connection when one is lost.
pub(crate) async fn follow(server: &Server, id: &str, mut tell: impl FnMut(&str, Option<&str>)) -> End {
    let mut session: Option<SshSession> = None;
    let mut heard = Instant::now();
    loop {
        if session.as_ref().is_none_or(SshSession::is_closed) {
            session = match tokio::time::timeout(ANSWER_WITHIN, service::ssh_session_long_lived(server)).await {
                Ok(Ok(session)) => Some(session),
                _ => None,
            };
        }
        let seen = match &session {
            Some(session) => look(session, server).await,
            None => Err("no connection".to_string()),
        };
        match (seen, &session) {
            (Ok(Some(seen)), Some(session)) if seen.id == id => {
                heard = Instant::now();
                tell(&seen.log, None);
                match seen.result.as_deref() {
                    None => {}
                    Some("ok") => return End::Finished(check_again(session, server).await),
                    Some(result) => return End::Finished(Err(why(result))),
                }
            }
            (Ok(_), _) => return End::Finished(Err("The log of this installation is no longer on the server.".to_string())),
            (Err(_), _) => {
                session = None;
                if heard.elapsed() > GIVE_UP {
                    return End::OutOfSight("The server has not answered for 30 minutes. The installation may still run there: open this page again later.".to_string());
                }
                tell("", Some("No connection to the server at the moment. The installation goes on there."));
            }
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

fn runs() -> &'static Mutex<HashMap<String, UpdatesRun>> {
    static RUNS: OnceLock<Mutex<HashMap<String, UpdatesRun>>> = OnceLock::new();
    RUNS.get_or_init(Default::default)
}

fn known_run(server_id: &str) -> Option<UpdatesRun> {
    runs().lock().ok()?.get(server_id).cloned()
}

pub(super) fn is_running(server_id: &str) -> bool {
    known_run(server_id).is_some_and(|run| run.status == Status::Running)
}

/// False when one is known to run already.
fn claim(server_id: &str) -> bool {
    let Ok(mut runs) = runs().lock() else { return false };
    if runs.get(server_id).is_some_and(|run| run.status == Status::Running) {
        return false;
    }
    let run = UpdatesRun { server_id: server_id.to_string(), status: Status::Running, log: String::new(), message: None };
    runs.insert(server_id.to_string(), run);
    true
}

fn release(server_id: &str) {
    if let Ok(mut runs) = runs().lock() {
        runs.remove(server_id);
    }
}

/// Which run of this server the app started and has not seen the end of. Kept over a restart of
/// the app, so that its result still gets into the audit log.
fn open_key(server_id: &str) -> String {
    format!("updates-run:{server_id}")
}

async fn open_run(pool: &DbPool, server_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM app_settings WHERE key = ?").bind(open_key(server_id)).fetch_optional(pool).await.ok().flatten()
}

async fn set_open_run(pool: &DbPool, server_id: &str, id: Option<&str>) -> Result<(), String> {
    match id {
        Some(id) => sqlx::query("INSERT OR REPLACE INTO app_settings (key, value) VALUES (?, ?)").bind(open_key(server_id)).bind(id),
        None => sqlx::query("DELETE FROM app_settings WHERE key = ?").bind(open_key(server_id)),
    }
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(map_err)
}

fn update(app: &AppHandle, server_id: &str, change: impl FnOnce(&mut UpdatesRun)) {
    let Ok(mut runs) = runs().lock() else { return };
    let Some(run) = runs.get_mut(server_id) else { return };
    let before = run.clone();
    change(run);
    if *run != before {
        let _ = app.emit("updates-run", run.clone());
    }
}

/// Follows a run in the background and writes down how it ended. `ours`: this app started it.
fn watch(app: AppHandle, pool: DbPool, server: Server, id: String, ours: bool) {
    tauri::async_runtime::spawn(async move {
        let end = follow(&server, &id, |log, problem| {
            update(&app, &server.id, |run| {
                if !log.is_empty() {
                    run.log = log.to_string();
                }
                run.message = problem.map(str::to_string);
            })
        })
        .await;
        let (word, result) = match end {
            End::Finished(result) => {
                if ours {
                    let detail = result.as_ref().ok().cloned();
                    audit::record(&pool, "server", &server.id, "install-updates", &server.name, detail, &result).await;
                    let _ = set_open_run(&pool, &server.id, None).await;
                }
                (if result.is_ok() { "updates installed" } else { "updates failed" }, result)
            }
            End::OutOfSight(text) => ("no answer during the updates", Err(text)),
        };
        let title = format!("{}: {word}", server.name);
        let status = if result.is_ok() { Status::Success } else { Status::Failed };
        let text = result.unwrap_or_else(|e| e);
        notify::send(&app, &title, &text);
        update(&app, &server.id, |run| {
            run.status = status;
            run.message = Some(text);
        });
    });
}

#[tauri::command]
pub async fn plan_updates(pool: State<'_, DbPool>, server_id: String) -> CmdResult<UpdatesPlan> {
    let server = service::find(pool.inner(), &server_id).await?;
    let mut plan = plan(&service::ssh_session_long_lived(&server).await?, &server).await?;
    plan.refused = match upkeep::doing(&server_id) {
        Some(what) => Some(format!("{what}.")),
        None => in_the_way(pool.inner(), &server_id).await?,
    };
    Ok(plan)
}

async fn begin(pool: &DbPool, server: &Server, id: &str) -> Result<(), String> {
    // After the claim: a deploy looks for one after it was recorded, so one of the two gives way.
    if let Some(why) = in_the_way(pool, &server.id).await? {
        return Err(why);
    }
    let session = service::ssh_session_long_lived(server).await?;
    // Before it starts: the app may be closed at any moment after that.
    set_open_run(pool, &server.id, Some(id)).await?;
    start(&session, server, id, WAIT_FOR_LOCK).await
}

#[tauri::command]
pub async fn install_updates(app: AppHandle, pool: State<'_, DbPool>, server_id: String) -> CmdResult<()> {
    let server = service::find(pool.inner(), &server_id).await?;
    if let Some(what) = upkeep::doing(&server_id) {
        return Err(what.to_string());
    }
    if !claim(&server_id) {
        return Err("Updates are already being installed on this server".to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    if let Err(e) = begin(pool.inner(), &server, &id).await {
        release(&server_id);
        audit::record(pool.inner(), "server", &server_id, "install-updates", &server.name, None, &Err::<(), _>(e.clone())).await;
        return Err(e);
    }
    watch(app, pool.inner().clone(), server, id, true);
    Ok(())
}

/// The run that goes on, also one that was started before the app was closed or from another
/// computer, or the one that this app saw end.
#[tauri::command]
pub async fn updates_run(app: AppHandle, pool: State<'_, DbPool>, server_id: String) -> CmdResult<Option<UpdatesRun>> {
    if let Some(run) = known_run(&server_id).filter(|run| run.status == Status::Running) {
        return Ok(Some(run));
    }
    let server = service::find(pool.inner(), &server_id).await?;
    let ours = open_run(pool.inner(), &server_id).await;
    // Without root nothing can be read there, and nothing can have been started.
    let Ok(seen) = look(&service::ssh_session_long_lived(&server).await?, &server).await else {
        return Ok(known_run(&server_id));
    };
    if let Some(seen) = seen.filter(|seen| seen.result.is_none() || ours.as_deref() == Some(&seen.id)) {
        if claim(&server_id) {
            update(&app, &server_id, |run| run.log = seen.log);
            let ours = ours.as_deref() == Some(&seen.id);
            watch(app, pool.inner().clone(), server, seen.id, ours);
        }
    }
    Ok(known_run(&server_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMULATED: &str = "Reading package lists...\nThe following packages have been kept back:\n  grub-pc linux-generic\n  tar\nThe following NEW packages will be installed:\n  libnew1\nThe following packages will be upgraded:\n  openssl\n1 upgraded\n\
Inst openssl [3.0.1] (3.0.2 Ubuntu:24.04/noble-security [amd64])\nInst libnew1 (1.0 Debian:12/stable [amd64])\nInst docker.io [20] (24 Ubuntu:24.04/noble-updates [amd64]) []\nConf openssl (3.0.2)\n";

    fn output(parts: [&str; 5]) -> String {
        parts.join(&format!("\n{SECTION}\n"))
    }

    #[test]
    fn a_plan_names_what_changes_and_what_does_not() {
        let docker = "yes\n/web\talways\trunning\n/tool\tno\trunning";
        let plan = read_plan(&output(["unattended-upgr", "", SIMULATED, "", docker]), "").unwrap();
        assert_eq!(plan.held_back, ["grub-pc", "linux-generic", "tar"]);
        assert_eq!(plan.packages[0], Package { name: "openssl".into(), from: Some("3.0.1".into()), to: "3.0.2".into(), security: true });
        assert_eq!((plan.packages[1].from.as_deref(), plan.packages[1].security), (None, false));
        assert_eq!(plan.docker.unwrap().running.len(), 2);
        assert!(plan.waits_for.unwrap().contains("unattended-upgrades"));

        let without = SIMULATED.replace("docker.io", "vim");
        assert_eq!(read_plan(&output(["", "", &without, "", docker]), "").unwrap().docker, None);
    }

    #[test]
    fn trouble_is_told_apart() {
        let broken = "E: Unmet dependencies. Try 'apt --fix-broken install'\nE: failed";
        assert!(read_plan(&output(["", "", broken, "", ""]), "").unwrap_err().contains("Unmet dependencies"));
        // That is repaired first, so it is no reason to refuse.
        let plan = read_plan(&output(["", "vim", broken, "/usr has 3 MB free", ""]), "W: no key").unwrap();
        assert_eq!(plan.half_installed, ["vim"]);
        assert_eq!(plan.no_space.as_deref(), Some("/usr has 3 MB free"));
        assert_eq!(plan.warning.as_deref(), Some("W: no key"));
    }

    #[test]
    fn only_one_run_per_server() {
        assert!(claim("one-run") && !claim("one-run") && is_running("one-run"));
        assert_eq!(upkeep::doing("one-run"), Some("Updates are being installed on this server"));
        release("one-run");
        assert!(!is_running("one-run"));
    }
}
