//! Backups of the databases that run in a cluster. They are kept on this computer, in the same
//! folders as the copies of a project's backups, and not in the cluster: they would be lost with
//! it. A second place can be one of the servers.

use super::commands::copies_folder;
use super::copies::{merge, part, private_file, too_many, Place};
use super::engines::{self, Kind};
use super::schedule::{self, ScheduleState};
use super::service::{self, checked, relative, Backup, Busy, Database, Found, Reason, KEEP};
use crate::audit;
use crate::cluster::model::Cluster;
use crate::cluster::service::{connect_once, ensure_writable, ClusterConn, SharedClusterManager};
use crate::db::DbPool;
use crate::error::{map_err, CmdResult};
use crate::k8s::snapshot::pod_status;
use crate::notify;
use crate::pipeline::SharedPipelineRegistry;
use crate::ssh::shell_quote;
use futures::StreamExt;
use k8s_openapi::api::core::v1::{Container, Pod};
use kube::api::{AttachParams, ListParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, State};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

/// The last bytes of a complete backup, taken off again. The connection to a pod can end early
/// without an error.
const END: &[u8] = b"\npanel-backup-is-complete\n";
const LOOK: Duration = Duration::from_secs(60);
/// Only so that a connection that hangs does not block all later backups.
const TRANSFER: Duration = Duration::from_secs(6 * 3600);
/// Names in an image that is worth a look even without a volume.
const IMAGES: [&str; 14] = ["postgres", "postgis", "timescale", "pgvector", "spilo", "mysql", "mariadb", "percona", "mongo", "redis", "valkey", "mssql", "oracle", "database/free"];
const SYSTEM: [&str; 3] = ["kube-system", "kube-public", "kube-node-lease"];

#[derive(Debug, Clone)]
pub struct Target {
    /// `service` is `namespace.workload`, `container` the container in the pod.
    pub database: Database,
    namespace: String,
    pod: String,
    /// Redis: what its start command gives as the password.
    password: String,
}

#[derive(Debug, Default)]
pub struct Look {
    pub targets: Vec<Target>,
    pub not_covered: Vec<String>,
    /// Databases that this app supports, and that did not answer.
    pub failed: Vec<String>,
}

/// Runs a script in a container. `input` comes with its length: not every cluster tells the
/// program in the pod that its input is over.
async fn exec<W: AsyncWrite + Unpin>(
    client: &Client,
    target: &Target,
    script: &str,
    input: Option<(u64, &mut (dyn AsyncRead + Unpin + Send))>,
    output: &mut W,
    limit: Duration,
) -> Result<(), String> {
    let script = shell_quote(script);
    // The password through stdin: a command is written to the audit log of the cluster.
    let with_password = target.database.kind == Kind::Redis;
    let read = if with_password { "IFS= read -r PANEL_PASSWORD; export PANEL_PASSWORD\n" } else { "" };
    let command = match &input {
        Some((length, _)) => format!("{read}head -c {length} | sh -c {script} sh \"$1\""),
        None => format!("{read}sh -c {script} sh \"$1\" </dev/null"),
    };
    let params = AttachParams::default()
        .container(&target.database.container)
        .stdin(with_password || input.is_some())
        .stdout(true)
        .stderr(true)
        .max_stdin_buf_size(256 * 1024)
        .max_stdout_buf_size(256 * 1024);
    let run = async {
        let pods = Api::<Pod>::namespaced(client.clone(), &target.namespace);
        let mut process = pods
            .exec(&target.pod, ["sh", "-c", &command, "sh", &target.database.name], &params)
            .await
            .map_err(|e| e.to_string())?;
        let stdin = process.stdin();
        let mut stdout = process.stdout().ok_or("No output stream")?;
        let stderr = process.stderr().ok_or("No error stream")?;
        let status = process.take_status().ok_or("No exit status")?;

        let send = async {
            if let Some(mut stdin) = stdin {
                // A program that stops early says why in stderr; that it no longer reads is no news.
                if with_password && stdin.write_all(format!("{}\n", target.password).as_bytes()).await.is_err() {
                    return Ok(());
                }
                if let Some((_, input)) = input {
                    let mut buffer = vec![0; 128 * 1024];
                    loop {
                        let count = input.read(&mut buffer).await.map_err(|e| e.to_string())?;
                        if count == 0 || stdin.write_all(&buffer[..count]).await.is_err() {
                            break;
                        }
                    }
                }
                let _ = stdin.flush().await;
                // Kept open until the program ends: closing it can end the whole connection.
                std::future::pending::<()>().await;
            }
            std::future::pending::<Result<(), String>>().await
        };
        let mut errors = Vec::new();
        let receive = async {
            let mut stderr = stderr.take(64 * 1024);
            let (copied, _) = tokio::join!(tokio::io::copy(&mut stdout, output), stderr.read_to_end(&mut errors));
            copied.map_err(|e| e.to_string())
        };
        tokio::select! {
            sent = send => sent?,
            received = receive => { received?; }
        }
        match status.await {
            Some(status) if status.status.as_deref() == Some("Success") => Ok(()),
            status => {
                let text = String::from_utf8_lossy(&errors);
                let text = text.trim();
                let start = text.char_indices().rev().nth(1500).map_or(0, |(index, _)| index);
                Err(match (text.is_empty(), status.and_then(|s| s.message)) {
                    (false, _) => text[start..].to_string(),
                    (true, Some(message)) => message,
                    (true, None) => "The connection to the pod ended early".to_string(),
                })
            }
        }
    };
    tokio::time::timeout(limit, run).await.map_err(|_| "The pod did not answer in time".to_string())?
}

async fn ask(client: &Client, target: &Target, script: &str) -> Result<String, String> {
    let mut output = Vec::new();
    exec(client, target, script, None, &mut output, LOOK).await?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

/// `--requirepass x` in the start command, also when it is one line for a shell.
fn password_of(container: &Container) -> String {
    let words = container.command.iter().chain(&container.args).flatten();
    let words: Vec<&str> = words.flat_map(|w| w.split_whitespace()).map(|w| w.trim_matches(['"', '\''])).collect();
    let at = words.iter().position(|w| *w == "--requirepass");
    at.and_then(|at| words.get(at + 1)).unwrap_or(&"").to_string()
}

/// The Deployment, StatefulSet or whatever made the pod.
fn workload(pod: &Pod) -> String {
    let name = pod.metadata.name.clone().unwrap_or_default();
    let Some(owner) = pod.metadata.owner_references.as_ref().and_then(|owners| owners.first()) else { return name };
    let hash = pod.metadata.labels.as_ref().and_then(|labels| labels.get("pod-template-hash"));
    match hash.and_then(|hash| owner.name.strip_suffix(&format!("-{hash}"))) {
        Some(deployment) if owner.kind == "ReplicaSet" => deployment.to_string(),
        _ => owner.name.clone(),
    }
}

fn keeps_data(pod: &Pod, container: &Container) -> bool {
    let volumes = pod.spec.as_ref().and_then(|s| s.volumes.as_deref()).unwrap_or_default();
    let lasting = |name: &str| volumes.iter().any(|v| v.name == name && (v.persistent_volume_claim.is_some() || v.host_path.is_some()));
    container.volume_mounts.iter().flatten().any(|mount| lasting(&mount.name))
}

/// A container of a workload: `namespace.workload` and its name.
type Source = (String, String);

/// The volume claims that a container mounts.
fn claims<'a>(pod: &'a Pod, container: &'a Container) -> impl Iterator<Item = &'a str> {
    let volumes = pod.spec.as_ref().and_then(|s| s.volumes.as_deref()).unwrap_or_default();
    container.volume_mounts.iter().flatten().filter_map(|mount| {
        let volume = volumes.iter().find(|v| v.name == mount.name)?;
        Some(volume.persistent_volume_claim.as_ref()?.claim_name.as_str())
    })
}

/// The claims of which no container is `told`: neither backed up nor named as a problem. Without
/// this, files and data of an unknown kind would be left out in silence. `mounts` is by namespace
/// and claim, since a container next to a database can mount the same one.
fn left_out(mounts: &BTreeMap<(String, String), BTreeSet<Source>>, told: &BTreeSet<Source>) -> Vec<String> {
    let silent = mounts.iter().filter(|(_, sources)| sources.is_disjoint(told));
    silent
        .filter_map(|((_, claim), sources)| Some(format!("{}: volume {claim} has no database that this app knows", sources.first()?.0)))
        .collect()
}

/// Which of the variables that tell the engine are set in the container. Never their values.
fn marks_script() -> String {
    let names: Vec<&str> = engines::ALL.iter().flat_map(|kind| kind.engine().marks()).copied().collect();
    format!("for v in {}; do eval \"[ -n \\\"\\${{$v+x}}\\\" ]\" && echo $v; done; true", names.join(" "))
}

/// The copies of one container of a workload. One of them is enough, best the one that can be
/// written to.
async fn look_into(client: &Client, copies: Vec<(Target, String)>) -> Look {
    let mut look = Look::default();
    let Some((first, image)) = copies.first() else { return look };
    let service = first.database.service.clone();
    let named = IMAGES.iter().any(|part| image.contains(part));
    let marks = match ask(client, first, &marks_script()).await {
        Ok(marks) => marks,
        Err(e) => {
            // Not every container has a shell.
            if named {
                look.failed.push(format!("{service}: {e}"));
            }
            return look;
        }
    };
    let known = engines::of_variables(marks.split_whitespace());
    let kind = known.unwrap_or(Kind::Sqlite);
    let mut error = None;
    for (mut target, _) in copies {
        target.database.kind = kind;
        let mut found = Found::default();
        match ask(client, &target, &kind.engine().list()).await.and_then(|names| found.add(&target.database, &names)) {
            Ok(primary) => {
                error = None;
                look.not_covered = found.not_covered;
                look.targets = found.databases.into_iter().map(|database| Target { database, ..target.clone() }).collect();
                if primary {
                    break;
                }
            }
            Err(e) => error = Some(e),
        }
    }
    match error {
        Some(e) if known.is_some() && look.targets.is_empty() => look.failed.push(format!("{service}: {e}")),
        _ if known.is_none() && named && look.targets.is_empty() => {
            look.not_covered.push(format!("{service}: the image is not built like the official one, so this app does not know how to sign in"));
        }
        _ => {}
    }
    look
}

/// The databases in the running pods.
pub async fn find(client: &Client, namespaces: Option<&[String]>) -> Result<Look, String> {
    let mut pods = Vec::new();
    match namespaces {
        None => pods = Api::<Pod>::all(client.clone()).list(&ListParams::default()).await.map_err(map_err)?.items,
        Some(names) => {
            for name in names {
                pods.extend(Api::<Pod>::namespaced(client.clone(), name).list(&ListParams::default()).await.map_err(map_err)?.items);
            }
        }
    }
    let mut look = Look::default();
    let mut groups: BTreeMap<Source, Vec<(Target, String)>> = BTreeMap::new();
    let mut mounts: BTreeMap<(String, String), BTreeSet<Source>> = BTreeMap::new();
    let mut told: BTreeSet<Source> = BTreeSet::new();
    for pod in pods.iter().filter(|pod| pod_status(pod).1) {
        let namespace = pod.metadata.namespace.clone().unwrap_or_default();
        if SYSTEM.contains(&namespace.as_str()) {
            continue;
        }
        for container in pod.spec.iter().flat_map(|spec| &spec.containers) {
            let image = container.image.clone().unwrap_or_default();
            let service = format!("{namespace}.{}", workload(pod));
            let source = (service.clone(), container.name.clone());
            for claim in claims(pod, container) {
                mounts.entry((namespace.clone(), claim.to_string())).or_default().insert(source.clone());
            }
            if let Some(name) = service::not_supported(&image) {
                told.insert(source);
                look.not_covered.push(format!("{service}: {name} is not supported"));
                continue;
            }
            if !keeps_data(pod, container) && !IMAGES.iter().any(|part| image.contains(part)) {
                continue;
            }
            let target = Target {
                database: Database { service: service.clone(), name: String::new(), kind: Kind::Sqlite, container: container.name.clone() },
                namespace: namespace.clone(),
                pod: pod.metadata.name.clone().unwrap_or_default(),
                password: password_of(container),
            };
            groups.entry(source).or_default().push((target, image));
        }
    }
    let looks: Vec<(Source, Look)> = futures::stream::iter(groups.into_iter().map(|(source, mut copies)| async move {
        copies.sort_by(|a, b| a.0.pod.cmp(&b.0.pod));
        (source, look_into(client, copies).await)
    }))
    .buffered(8)
    .collect()
    .await;
    for (source, one) in looks {
        if !(one.targets.is_empty() && one.not_covered.is_empty() && one.failed.is_empty()) {
            told.insert(source);
        }
        look.not_covered.extend(one.not_covered);
        look.failed.extend(one.failed);
        for mut target in one.targets {
            // Two containers of one pod with a database of the same name.
            if look.targets.iter().any(|t| t.database.service == target.database.service && t.database.name == target.database.name) {
                target.database.service = format!("{}.{}", target.database.service, target.database.container);
            }
            checked("workload", &target.database.service)?;
            look.targets.push(target);
        }
    }
    look.not_covered.extend(left_out(&mounts, &told));
    look.not_covered.sort();
    look.not_covered.dedup();
    Ok(look)
}

/// Writes one backup and returns its file name. It only gets its name once it is complete.
pub async fn dump(client: &Client, root: &Path, cluster_id: &str, target: &Target, reason: Reason) -> Result<String, String> {
    let database = &target.database;
    let name = service::file_name(database.kind, reason);
    let path = root.join(relative(cluster_id, &database.service, &database.name, &name)?);
    let half = part(&path);
    let made = async {
        let mut file = private_file(&half).await.map_err(map_err)?;
        let script = format!("sh -c {} sh \"$1\" && printf '%s' {}", shell_quote(&database.kind.engine().dump()), shell_quote(&String::from_utf8_lossy(END)));
        exec(client, target, &script, None, &mut file, TRANSFER).await?;
        file.flush().await.map_err(map_err)?;
        take_off_the_end(&half).await?;
        tokio::fs::rename(&half, &path).await.map_err(map_err)
    }
    .await;
    if let Err(e) = made {
        let _ = tokio::fs::remove_file(&half).await;
        return Err(format!("Backup of {} ({}) failed: {e}", database.name, database.service));
    }
    Ok(name)
}

async fn take_off_the_end(path: &Path) -> Result<(), String> {
    let mut file = tokio::fs::OpenOptions::new().read(true).write(true).open(path).await.map_err(map_err)?;
    let length = file.metadata().await.map_err(map_err)?.len();
    let data = length.checked_sub(END.len() as u64).filter(|data| *data > 0).ok_or("It is not complete")?;
    file.seek(std::io::SeekFrom::Start(data)).await.map_err(map_err)?;
    let mut end = Vec::new();
    file.read_to_end(&mut end).await.map_err(map_err)?;
    if end != END {
        return Err("It is not complete".to_string());
    }
    file.set_len(data).await.map_err(map_err)?;
    file.sync_all().await.map_err(map_err)
}

/// Removes the oldest of the backups the app made by itself.
async fn thin_out(place: &Place, cluster_id: &str) {
    let Ok(all) = place.list(cluster_id).await else { return };
    for (reason, keep) in [(Reason::BeforeDeploy, KEEP), (Reason::BeforeRestore, KEEP)] {
        for old in too_many(&all, reason.as_str(), keep) {
            let _ = place.delete(cluster_id, &old.service, &old.database, &old.file).await;
        }
    }
    place.thin_out(cluster_id).await;
}

/// Backs up every database there is. One that fails does not keep the others from it, but the
/// whole is then no success.
pub async fn dump_all(client: &Client, root: &Path, cluster: &Cluster, reason: Reason, only: impl Fn(&Database) -> bool) -> Result<Look, String> {
    let look = find(client, cluster.namespace_list().as_deref()).await?;
    let mut failed = look.failed.clone();
    for target in look.targets.iter().filter(|t| only(&t.database)) {
        if let Err(e) = dump(client, root, &cluster.id, target, reason).await {
            failed.push(e);
        }
    }
    thin_out(&Place::Local(root.to_path_buf()), &cluster.id).await;
    if failed.is_empty() {
        Ok(look)
    } else {
        Err(failed.join("\n"))
    }
}

async fn feed(client: &Client, path: &Path, target: &Target, script: &str) -> Result<(), String> {
    let mut file = tokio::fs::File::open(path).await.map_err(|e| format!("{}: {e}", path.display()))?;
    let length = file.metadata().await.map_err(map_err)?.len();
    exec(client, target, script, Some((length, &mut file)), &mut tokio::io::sink(), TRANSFER).await
}

/// Puts a database back to a backup. What it holds now is backed up first; returns that file.
pub async fn restore(client: &Client, root: &Path, cluster: &Cluster, service: &str, name: &str, file: &str) -> Result<String, String> {
    let path = root.join(relative(&cluster.id, service, name, file)?);
    let look = find(client, cluster.namespace_list().as_deref()).await?;
    let target = look
        .targets
        .iter()
        .find(|t| t.database.service == service && t.database.name == name)
        .ok_or_else(|| format!("No running pod of {service} has a database {name}"))?;
    let engine = target.database.kind.engine();
    if !file.ends_with(&format!(".{}", engine.extension)) {
        return Err("The backup is of another kind of database".to_string());
    }
    feed(client, &path, target, &engine.check()).await.map_err(service::nothing_changed)?;
    let before = dump(client, root, &cluster.id, target, Reason::BeforeRestore).await?;
    let Err(error) = feed(client, &path, target, &engine.restore()).await else {
        // Not earlier: the backup being restored may be one of the oldest.
        thin_out(&Place::Local(root.to_path_buf()), &cluster.id).await;
        return Ok(before);
    };
    if engine.all_or_nothing {
        return Err(service::nothing_changed(error));
    }
    let path = root.join(relative(&cluster.id, service, name, &before)?);
    Err(service::put_back(name, &before, error, feed(client, &path, target, &engine.restore()).await))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, FromRow)]
pub struct Settings {
    /// `daily`, `weekly`, or none
    pub schedule: Option<String>,
    pub hour: i64,
    /// A server's id
    pub copy_to: Option<String>,
    pub before_deploy: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { schedule: None, hour: 3, copy_to: None, before_deploy: false }
    }
}

pub async fn migrate(pool: &DbPool) -> anyhow::Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS cluster_backups (
            cluster_id TEXT PRIMARY KEY REFERENCES clusters(id) ON DELETE CASCADE,
            schedule TEXT,
            hour INTEGER NOT NULL DEFAULT 3,
            copy_to TEXT,
            before_deploy INTEGER NOT NULL DEFAULT 0,
            since TEXT NOT NULL,
            tried_at TEXT,
            done_at TEXT,
            error TEXT
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn settings(pool: &DbPool, cluster_id: &str) -> Result<Settings, String> {
    let row = sqlx::query_as("SELECT schedule, hour, copy_to, before_deploy FROM cluster_backups WHERE cluster_id = ?")
        .bind(cluster_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)?;
    Ok(row.unwrap_or_default())
}

async fn state(pool: &DbPool, cluster_id: &str) -> Result<Option<ScheduleState>, String> {
    sqlx::query_as("SELECT since, tried_at, done_at, error FROM cluster_backups WHERE cluster_id = ? AND schedule IS NOT NULL")
        .bind(cluster_id)
        .fetch_optional(pool)
        .await
        .map_err(map_err)
}

/// A schedule starts when it is set: a time that passed before is not made up for.
pub async fn save(pool: &DbPool, cluster_id: &str, settings: &Settings) -> Result<(), String> {
    schedule::check(settings.schedule.as_deref(), settings.hour)?;
    sqlx::query(
        "INSERT INTO cluster_backups (cluster_id, schedule, hour, copy_to, before_deploy, since) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(cluster_id) DO UPDATE SET
            since = CASE WHEN schedule IS excluded.schedule AND hour = excluded.hour THEN since ELSE excluded.since END,
            error = CASE WHEN schedule IS excluded.schedule AND hour = excluded.hour THEN error END,
            schedule = excluded.schedule, hour = excluded.hour, copy_to = excluded.copy_to, before_deploy = excluded.before_deploy",
    )
    .bind(cluster_id)
    .bind(&settings.schedule)
    .bind(settings.hour)
    .bind(&settings.copy_to)
    .bind(settings.before_deploy)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(map_err)?;
    Ok(())
}

/// Brings the second place up to date, when there is one.
async fn copy(pool: &DbPool, root: &Path, cluster_id: &str) -> Result<(), String> {
    let copied = async {
        match Place::of(pool, root, settings(pool, cluster_id).await?.copy_to.as_deref()).await? {
            Some(place) => place.sync_from_here(root, cluster_id).await,
            None => Ok(()),
        }
    };
    copied.await.map_err(|e| format!("The backup is on this computer, but it was not copied. {e}"))
}

/// Before a deploy: one line for each database.
pub async fn before_deploy(conn: &ClusterConn, root: &Path) -> Result<Vec<String>, String> {
    let _busy = Busy::start(&conn.cluster.id)?;
    let look = dump_all(&conn.client, root, &conn.cluster, Reason::BeforeDeploy, |_| true).await?;
    if look.targets.is_empty() && look.not_covered.is_empty() {
        return Ok(vec!["No running database found: nothing was backed up.".to_string()]);
    }
    let done = look.targets.iter().map(|t| format!("Backed up {} ({}).", t.database.name, t.database.service));
    Ok(done.chain(look.not_covered.iter().map(|what| format!("Not backed up. {what}"))).collect())
}

async fn run_if_due(app: &AppHandle, pool: &DbPool, cluster: Cluster) -> Result<(), String> {
    let settings = settings(pool, &cluster.id).await?;
    let (Some(every), Some(state)) = (settings.schedule.as_deref(), state(pool, &cluster.id).await?) else { return Ok(()) };
    let Some(slot) = schedule::due(&state, every, settings.hour) else { return Ok(()) };
    let Ok(_busy) = Busy::start(&cluster.id) else { return Ok(()) };

    let (id, name, root) = (cluster.id.clone(), cluster.name.clone(), copies_folder(app));
    let tried_at = chrono::Utc::now();
    let result = async {
        let conn = connect_once(pool, cluster).await?;
        let made = Place::Local(root.clone()).list(&id).await?;
        // One that has its backup from an earlier try does not get another.
        let look = dump_all(&conn.client, &root, &conn.cluster, Reason::Schedule, |d| !schedule::is_made(&made, d, slot)).await?;
        if look.targets.is_empty() {
            return Err("No database that can be backed up is running in this cluster".to_string());
        }
        copy(pool, &root, &id).await
    }
    .await;
    audit::record(pool, "cluster", &id, "scheduled-backup", &name, None, &result).await;
    sqlx::query("UPDATE cluster_backups SET tried_at = ?1, error = ?2, done_at = CASE WHEN ?2 IS NULL THEN ?1 ELSE done_at END WHERE cluster_id = ?3")
        .bind(tried_at.to_rfc3339())
        .bind(result.as_ref().err())
        .bind(&id)
        .execute(pool)
        .await
        .map_err(map_err)?;
    if let (Err(e), true) = (&result, schedule::is_first_try(&state, slot)) {
        notify::send(app, &format!("{name}: scheduled backup failed"), e);
    }
    Ok(())
}

pub async fn watch(app: AppHandle, pool: DbPool) {
    loop {
        tokio::time::sleep(schedule::EVERY).await;
        let clusters = sqlx::query_as::<_, Cluster>("SELECT * FROM clusters WHERE id IN (SELECT cluster_id FROM cluster_backups WHERE schedule IS NOT NULL)")
            .fetch_all(&pool)
            .await
            .unwrap_or_default();
        for cluster in clusters {
            let name = cluster.name.clone();
            if let Err(e) = run_if_due(&app, &pool, cluster).await {
                eprintln!("Scheduled backup of {name}: {e}");
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ClusterBackups {
    pub databases: Vec<Database>,
    /// The backups can be listed even when the cluster cannot be reached.
    pub databases_error: Option<String>,
    pub not_covered: Vec<String>,
    /// `on_server` = on this computer.
    pub backups: Vec<Backup>,
    pub copies_error: Option<String>,
    pub settings: Settings,
    pub state: Option<ScheduleState>,
}

#[tauri::command]
pub async fn list_cluster_backups(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<ClusterBackups> {
    let (pool, root) = (pool.inner(), copies_folder(&app));
    let settings = settings(pool, &cluster_id).await?;
    let look = async {
        let conn = clusters.get(pool, &cluster_id).await?;
        find(&conn.client, conn.cluster.namespace_list().as_deref()).await
    };
    let copies = async {
        match Place::of(pool, &root, settings.copy_to.as_deref()).await? {
            Some(place) => place.list(&cluster_id).await,
            None => Ok(Vec::new()),
        }
    };
    let (look, copies) = tokio::join!(look, copies);
    let (look, databases_error) = match look {
        Ok(look) => (look, None),
        Err(e) => (Look::default(), Some(e)),
    };
    let (copies, copies_error) = match copies {
        Ok(copies) => (copies, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    Ok(ClusterBackups {
        databases: look.targets.into_iter().map(|t| t.database).collect(),
        databases_error,
        not_covered: look.failed.into_iter().chain(look.not_covered).collect(),
        backups: merge(Place::Local(root).list(&cluster_id).await?, copies),
        copies_error,
        state: state(pool, &cluster_id).await?,
        settings,
    })
}

#[tauri::command]
pub async fn set_cluster_backup_settings(pool: State<'_, DbPool>, cluster_id: String, settings: Settings) -> CmdResult<()> {
    save(pool.inner(), &cluster_id, &settings).await
}

/// Returns how many databases were backed up.
#[tauri::command]
pub async fn backup_cluster_now(app: AppHandle, pool: State<'_, DbPool>, clusters: State<'_, SharedClusterManager>, cluster_id: String) -> CmdResult<usize> {
    let _busy = Busy::start(&cluster_id)?;
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    let root = copies_folder(&app);
    let result = async {
        let look = dump_all(&conn.client, &root, &conn.cluster, Reason::Manual, |_| true).await?;
        if look.targets.is_empty() {
            return Err("No database that can be backed up is running in this cluster".to_string());
        }
        copy(pool.inner(), &root, &cluster_id).await?;
        Ok(look.targets.len())
    }
    .await;
    audit::record(pool.inner(), "cluster", &cluster_id, "backup", &conn.cluster.name, None, &result).await;
    result
}

/// Replaces what the database holds. Returns the backup that was made of it just before.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn restore_cluster_backup(
    app: AppHandle,
    pool: State<'_, DbPool>,
    clusters: State<'_, SharedClusterManager>,
    runs: State<'_, SharedPipelineRegistry>,
    cluster_id: String,
    service: String,
    database: String,
    file: String,
) -> CmdResult<String> {
    let conn = clusters.get(pool.inner(), &cluster_id).await?;
    ensure_writable(&conn.cluster)?;
    let _busy = Busy::start(&cluster_id)?;
    // After taking the lock: a deploy looks at the lock after it is registered, so one of them stops.
    if runs.is_running(&cluster_id).await {
        return Err("The cluster is being deployed to. Restore when the deploy has ended.".to_string());
    }
    let root = copies_folder(&app);
    let is_it = |b: &&Backup| b.service == service && b.database == database && b.file == file;
    let result = async {
        // One that is only left as a copy comes back to this computer first.
        if !Place::Local(root.clone()).list(&cluster_id).await?.iter().any(|b| is_it(&b)) {
            let settings = settings(pool.inner(), &cluster_id).await?;
            if let Some(place) = Place::of(pool.inner(), &root, settings.copy_to.as_deref()).await? {
                if let Some(copy) = place.list(&cluster_id).await?.iter().find(is_it) {
                    place.bring_here(&root, &cluster_id, copy).await?;
                }
            }
        }
        restore(&conn.client, &root, &conn.cluster, &service, &database, &file).await
    }
    .await;
    let target = format!("{service}/{database}");
    audit::record(pool.inner(), "cluster", &cluster_id, "restore-backup", &target, Some(file), &result).await;
    result
}

#[tauri::command]
pub async fn delete_cluster_backup(app: AppHandle, pool: State<'_, DbPool>, cluster_id: String, service: String, database: String, file: String) -> CmdResult<()> {
    let _busy = Busy::start(&cluster_id)?;
    let root: PathBuf = copies_folder(&app);
    let result = async {
        let settings = settings(pool.inner(), &cluster_id).await?;
        // The copy first: a copy that is left behind would be the harder one to notice.
        let second = Place::of(pool.inner(), &root, settings.copy_to.as_deref()).await?;
        for place in second.into_iter().chain([Place::Local(root.clone())]) {
            if place.list(&cluster_id).await?.iter().any(|b| b.service == service && b.database == database && b.file == file) {
                place.delete(&cluster_id, &service, &database, &file).await?;
            }
        }
        Ok(())
    }
    .await;
    let target = format!("{service}/{database}");
    audit::record(pool.inner(), "cluster", &cluster_id, "delete-backup", &target, Some(file), &result).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pod(value: serde_json::Value) -> Pod {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_pod_is_named_after_what_made_it() {
        let owned = |kind: &str, owner: &str, hash: Option<&str>| {
            workload(&pod(json!({ "metadata": { "name": "x-1", "labels": hash.map(|h| json!({ "pod-template-hash": h })),
                "ownerReferences": [{ "apiVersion": "v1", "kind": kind, "name": owner, "uid": "u" }] } })))
        };
        assert_eq!(owned("ReplicaSet", "shop-db-5c9", Some("5c9")), "shop-db");
        assert_eq!(owned("StatefulSet", "pg", None), "pg");
        assert_eq!(workload(&pod(json!({ "metadata": { "name": "alone" } }))), "alone");
    }

    #[test]
    fn a_volume_that_nothing_speaks_for_is_named() {
        let files = pod(json!({ "metadata": {}, "spec": {
            "volumes": [{ "name": "data", "persistentVolumeClaim": { "claimName": "files" } }, { "name": "logs", "hostPath": { "path": "/var/log" } }, { "name": "tmp", "emptyDir": {} }],
            "containers": [{ "name": "main", "volumeMounts": [{ "name": "data", "mountPath": "/a" }, { "name": "logs", "mountPath": "/b" }, { "name": "tmp", "mountPath": "/c" }] }] } }));
        assert_eq!(claims(&files, &files.spec.as_ref().unwrap().containers[0]).collect::<Vec<_>>(), ["files"]);

        let source = |workload: &str, container: &str| (format!("shop.{workload}"), container.to_string());
        let claim = |name: &str| ("shop".to_string(), name.to_string());
        let mounts = BTreeMap::from([
            (claim("files"), BTreeSet::from([source("store", "main")])),
            (claim("pg"), BTreeSet::from([source("db", "exporter"), source("db", "postgres")])),
        ]);
        let told = BTreeSet::from([source("db", "postgres")]);
        assert_eq!(left_out(&mounts, &told), ["shop.store: volume files has no database that this app knows"]);
    }

    #[test]
    fn the_password_is_read_from_the_start_command() {
        let of = |command: serde_json::Value| password_of(&serde_json::from_value(json!({ "name": "c", "command": command, "args": [] })).unwrap());
        assert_eq!(of(json!(["redis-server", "--requirepass", "$(PASS)"])), "$(PASS)");
        assert_eq!(of(json!(["sh", "-c", "exec redis-server --save '' --requirepass \"$PASS\""])), "$PASS");
        assert_eq!(of(json!(["redis-server"])), "");
    }

    #[tokio::test]
    async fn only_a_complete_file_becomes_a_backup() {
        let path = std::env::temp_dir().join(format!("end-{}", uuid::Uuid::new_v4()));
        for (text, good) in [(&b"data"[..], false), (END, false), (b"da", false)] {
            tokio::fs::write(&path, text).await.unwrap();
            assert_eq!(take_off_the_end(&path).await.is_ok(), good);
        }
        tokio::fs::write(&path, [b"data", END].concat()).await.unwrap();
        take_off_the_end(&path).await.unwrap();
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"data");
        tokio::fs::remove_file(&path).await.unwrap();
    }

    #[tokio::test]
    async fn a_changed_schedule_starts_anew_and_a_changed_place_does_not() {
        let pool = crate::live_tests::pool().await;
        sqlx::query("INSERT INTO clusters (id, name, access_kind, created_at) VALUES ('c', 'c', 'kubeconfig', 'x')").execute(&pool).await.unwrap();
        assert_eq!(settings(&pool, "c").await.unwrap(), Settings::default());
        let mut own = Settings { schedule: Some("daily".into()), ..Default::default() };
        save(&pool, "c", &own).await.unwrap();
        sqlx::query("UPDATE cluster_backups SET since = 'long ago', error = 'e'").execute(&pool).await.unwrap();
        own.before_deploy = true;
        save(&pool, "c", &own).await.unwrap();
        let kept = state(&pool, "c").await.unwrap().unwrap();
        assert_eq!((kept.since.as_str(), kept.error.as_deref()), ("long ago", Some("e")));
        own.hour = 5;
        save(&pool, "c", &own).await.unwrap();
        let anew = state(&pool, "c").await.unwrap().unwrap();
        assert!(anew.since != "long ago" && anew.error.is_none());
        assert_eq!(settings(&pool, "c").await.unwrap(), own);
        own.hour = 24;
        assert!(save(&pool, "c", &own).await.is_err());
    }

    /// Reads and writes as PANEL_TEST_PANEL_KUBECONFIG, which has the rights of deploy/panel-rbac.yaml.
    /// The images must be in the cluster, or it must be able to get them.
    #[tokio::test]
    #[ignore]
    async fn live_42_backs_up_and_restores_the_databases_of_a_cluster() {
        use crate::live_tests;
        use k8s_openapi::api::apps::v1::Deployment;
        use k8s_openapi::api::core::v1::{Namespace, PersistentVolumeClaim};
        use kube::api::{DeleteParams, PostParams};
        let Ok(path) = std::env::var("PANEL_TEST_PANEL_KUBECONFIG") else { return };
        let pool = live_tests::pool().await;
        let admin = live_tests::conn().await;
        let (all, post) = (Api::<Namespace>::all(admin.client.clone()), PostParams::default());
        all.create(&post, &serde_json::from_value(json!({ "metadata": { "name": "panel-dbs" } })).unwrap()).await.unwrap();
        let volumes = Api::<PersistentVolumeClaim>::namespaced(admin.client.clone(), "panel-dbs");
        for name in ["notes", "files"] {
            volumes
                .create(&post, &serde_json::from_value(json!({ "metadata": { "name": name }, "spec": { "accessModes": ["ReadWriteOnce"], "resources": { "requests": { "storage": "10Mi" } } } })).unwrap())
                .await
                .unwrap();
        }
        let deployments = Api::<Deployment>::namespaced(admin.client.clone(), "panel-dbs");
        // See `live_46`: two images that only start for someone who agreed to their licenses.
        let licensed = std::env::var("PANEL_TEST_LICENSES").as_deref() == Ok("accepted");
        let mut servers = vec![
            ("pg", "postgres:17-alpine", json!([{ "name": "POSTGRES_PASSWORD", "value": "x" }, { "name": "POSTGRES_DB", "value": "shop" }]), json!([]), None),
            ("maria", "mariadb:11", json!([{ "name": "MARIADB_ROOT_PASSWORD", "value": "a'b" }, { "name": "MARIADB_DATABASE", "value": "shop" }]), json!([]), None),
            ("mongo", "mongo:8", json!([{ "name": "MONGO_INITDB_ROOT_USERNAME", "value": "root" }, { "name": "MONGO_INITDB_ROOT_PASSWORD", "value": "pw" }]), json!([]), None),
            ("cache", "redis:8", json!([{ "name": "SECRET", "value": "s3cret" }]), json!(["redis-server", "--requirepass", "$(SECRET)"]), None),
            ("notes", "python:3.13-alpine", json!([]), json!(["sleep", "3000"]), Some("notes")),
            ("web", "busybox:1.37", json!([]), json!(["sleep", "3000"]), None),
            ("files", "busybox:1.37", json!([]), json!(["sleep", "3000"]), Some("files")),
        ];
        if licensed {
            servers.push(("mssql", "mcr.microsoft.com/mssql/server:2022-latest", json!([{ "name": "ACCEPT_EULA", "value": "Y" }, { "name": "MSSQL_SA_PASSWORD", "value": "Pass-w0rd" }]), json!([]), None));
            servers.push(("oracle", "container-registry.oracle.com/database/free:latest", json!([]), json!([]), None));
        }
        for (name, image, env, args, mount) in servers {
            let mounts = mount.map_or(json!([]), |_| json!([{ "name": "data", "mountPath": "/data" }]));
            let claims = mount.map_or(json!([]), |claim| json!([{ "name": "data", "persistentVolumeClaim": { "claimName": claim } }]));
            let deployment = json!({ "metadata": { "name": name }, "spec": { "selector": { "matchLabels": { "app": name } }, "template": {
                "metadata": { "labels": { "app": name } },
                "spec": { "terminationGracePeriodSeconds": 1, "volumes": claims, "containers": [{ "name": "main", "image": image, "env": env, "args": args, "volumeMounts": mounts }] } } } });
            deployments.create(&post, &serde_json::from_value(deployment).unwrap()).await.unwrap();
        }
        let cluster = Cluster { id: "live-b".into(), kubeconfig_path: Some(path), context: None, namespaces: None, ..live_tests::cluster() };
        let panel = connect_once(&pool, cluster).await.unwrap();
        let client = &panel.client;
        // By hand, in the same container the app finds.
        let by_hand = |name: &'static str, script: &'static str| async move {
            let pods = Api::<Pod>::namespaced(client.clone(), "panel-dbs").list(&ListParams::default().labels(&format!("app={name}"))).await.map_err(map_err)?;
            let pod = pods.items.first().and_then(|p| p.metadata.name.clone()).ok_or("no pod")?;
            let database = Database { service: String::new(), name: String::new(), kind: Kind::Sqlite, container: "main".into() };
            ask(client, &Target { database, namespace: "panel-dbs".into(), pod, password: String::new() }, script).await
        };
        const PG: &str = "psql -h 127.0.0.1 -U postgres shop -At -v ON_ERROR_STOP=1 -c";
        let mut cases: Vec<(&str, &str, String, String, String)> = vec![
            ("pg", "shop", format!("{PG} \"CREATE TABLE t AS SELECT i, md5(i::text) || md5((i + 1)::text) AS s FROM generate_series(1, 400000) i\""), format!("{PG} 'DELETE FROM t WHERE i > 5; CREATE TABLE added (n int)'"), format!("{PG} \"SELECT count(*), md5(string_agg(s, '' ORDER BY i)), to_regclass('added') FROM t\"")),
            ("maria", "shop", "mariadb -h 127.0.0.1 -u root \"-pa'b\" shop -e 'CREATE TABLE t (n int); INSERT INTO t VALUES (1), (2)'".into(), "mariadb -u root \"-pa'b\" shop -e 'DROP TABLE t'".into(), "mariadb -u root \"-pa'b\" shop -N -e 'SHOW TABLES; SELECT SUM(n) FROM t' 2>&1 || true".into()),
            ("mongo", "shop", "mongosh --quiet -u root -p pw --authenticationDatabase admin shop --eval 'db.t.insertOne({ n: 1 })'".into(), "mongosh --quiet -u root -p pw --authenticationDatabase admin shop --eval 'db.t.drop(); db.added.insertOne({})'".into(), "mongosh --quiet -u root -p pw --authenticationDatabase admin shop --eval 'print(db.getCollectionNames(), db.t.countDocuments())'".into()),
            ("cache", "redis", "[ \"$(redis-cli -a s3cret set k one)\" = OK ]".into(), "redis-cli -a s3cret set k two".into(), "redis-cli -a s3cret get k".into()),
            ("notes", "data.n.db", "python3 -c \"import sqlite3; c = sqlite3.connect('/data/n.db'); c.execute('CREATE TABLE t AS SELECT 1 AS n'); c.commit()\"".into(), "python3 -c \"import sqlite3; c = sqlite3.connect('/data/n.db'); c.execute('DELETE FROM t'); c.commit()\"".into(), "python3 -c \"import sqlite3; print(sqlite3.connect('/data/n.db').execute('SELECT * FROM t').fetchall())\"".into()),
        ];
        if licensed {
            let mssql = |sql: &str| format!("/opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P Pass-w0rd -C -b -h -1 -W -Q \"SET NOCOUNT ON; {sql}\"");
            cases.push(("mssql", "shop", mssql("CREATE DATABASE shop; EXEC('SELECT TOP 100000 a.object_id AS n, NEWID() AS s INTO shop.dbo.t FROM sys.all_objects a, sys.all_objects b')"), mssql("DELETE TOP (9) FROM shop.dbo.t"), mssql("SELECT COUNT(*), CHECKSUM_AGG(CHECKSUM(*)) FROM shop.dbo.t")));
            let oracle = |sql: &str| format!("printf '%s\\n' 'WHENEVER SQLERROR EXIT FAILURE' 'SET HEADING OFF FEEDBACK OFF' \"{sql}\" | ORACLE_PDB_SID=FREEPDB1 sqlplus -s -l / as sysdba");
            cases.push(("oracle", "FREEPDB1.SHOP", oracle("CREATE USER shop IDENTIFIED BY abc QUOTA UNLIMITED ON users;\nCREATE TABLE shop.t AS SELECT level AS n, standard_hash(level) AS s FROM dual CONNECT BY level <= 50000;"), oracle("DELETE FROM shop.t WHERE n < 9;"), oracle("SELECT count(*) || ' ' || sum(ora_hash(s)) FROM shop.t;")));
        }
        let cases: &'static [_] = Box::leak(cases.into_boxed_slice());
        for (name, _, fill, ..) in cases {
            let mut last = String::new();
            for _ in 0..90 {
                match by_hand(name, fill).await {
                    Ok(_) => { last.clear(); break }
                    Err(e) => last = e,
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            assert!(last.is_empty(), "{name}: {last}");
        }
        let root = std::env::temp_dir().join(format!("live-cluster-{}", uuid::Uuid::new_v4()));
        let look = dump_all(client, &root, &panel.cluster, Reason::Manual, |_| true).await.unwrap();
        let names: Vec<_> = look.targets.iter().map(|t| (t.database.service.clone(), t.database.name.clone())).collect();
        let mut expected: Vec<_> = cases.iter().map(|(name, database, ..)| (format!("panel-dbs.{name}"), database.to_string())).collect();
        expected.sort();
        assert_eq!(names, expected);
        assert_eq!(look.not_covered, ["panel-dbs.files: volume files has no database that this app knows"]);
        let here = Place::Local(root.clone());
        let made = here.list("live-b").await.unwrap();
        assert_eq!(made.len(), cases.len());
        println!("{:?}", made.iter().map(|b| (&b.service, b.bytes)).collect::<Vec<_>>());

        for (name, database, _, change, state) in cases {
            let service = format!("panel-dbs.{name}");
            let backup = made.iter().find(|b| b.service == service).unwrap();
            let first = by_hand(name, state).await.unwrap();
            by_hand(name, change).await.unwrap();
            let changed = by_hand(name, state).await.unwrap();
            assert_ne!(first, changed, "{name}");
            // One that lost its end is refused.
            let whole = std::fs::read(&backup.path).unwrap();
            std::fs::write(&backup.path, &whole[..whole.len() * 9 / 10]).unwrap();
            let refused = restore(client, &root, &panel.cluster, &service, database, &backup.file).await.unwrap_err();
            assert!(refused.starts_with("Nothing was changed."), "{name}: {refused}");
            assert_eq!(by_hand(name, state).await.unwrap(), changed, "{name}");
            std::fs::write(&backup.path, &whole).unwrap();
            let before = restore(client, &root, &panel.cluster, &service, database, &backup.file).await.unwrap();
            assert_eq!(by_hand(name, state).await.unwrap(), first, "{name}");
            restore(client, &root, &panel.cluster, &service, database, &before).await.unwrap();
            assert_eq!(by_hand(name, state).await.unwrap(), changed, "{name}: back again");
        }
        let lines = before_deploy(&panel, &root).await.unwrap();
        assert_eq!(lines.len(), cases.len() + 1, "{lines:?}");
        let halves = std::process::Command::new("find").args([root.to_str().unwrap(), "-name", "*.part"]).output().unwrap();
        assert!(halves.stdout.is_empty());

        // A pod that is gone in the middle leaves no backup behind.
        let count = here.list("live-b").await.unwrap().len();
        let pg = look.targets.iter().find(|t| t.database.name == "shop" && t.database.service.ends_with("pg")).unwrap();
        let mut gone = pg.clone();
        gone.pod = "no-such-pod".into();
        assert!(dump(client, &root, "live-b", &gone, Reason::Manual).await.is_err());
        assert_eq!(here.list("live-b").await.unwrap().len(), count);
        std::fs::remove_dir_all(root).unwrap();
        all.delete("panel-dbs", &DeleteParams::default()).await.unwrap();
    }

    #[tokio::test]
    #[ignore]
    async fn live_43_copies_backups_from_here_to_a_server_and_back() {
        use crate::live_tests;
        let pool = live_tests::pool().await;
        let Some(server) = live_tests::docker_server(&pool).await else { return };
        let root = std::env::temp_dir().join(format!("live-43-{}", uuid::Uuid::new_v4()));
        let folder = root.join("live-43/shop.pg/shop");
        std::fs::create_dir_all(&folder).unwrap();
        let data: Vec<u8> = (0..3_000_000u32).flat_map(|n| n.to_le_bytes()).collect();
        for name in ["20261226T030000000Z-schedule.dump", "20261225T030000000Z-deploy.dump"] {
            std::fs::write(folder.join(name), &data).unwrap();
        }
        let place = Place::of(&pool, &root, Some(&server.id)).await.unwrap().unwrap();
        for _ in 0..2 {
            place.sync_from_here(&root, "live-43").await.unwrap();
        }
        let copies = place.list("live-43").await.unwrap();
        assert_eq!(copies.iter().map(|b| (b.reason.as_str(), b.bytes)).collect::<Vec<_>>(), [("schedule", data.len() as u64)]);
        std::fs::remove_dir_all(&root).unwrap();
        place.bring_here(&root, "live-43", &copies[0]).await.unwrap();
        assert!(std::fs::read(folder.join(&copies[0].file)).unwrap() == data);
        place.delete("live-43", "shop.pg", "shop", &copies[0].file).await.unwrap();
        assert!(place.list("live-43").await.unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
