use super::engines::{self, NO_TOOL, REPLICA};
use crate::project::env::ENV_FILE;
use crate::project::model::Project;
use crate::ssh::{shell_quote, SshSession};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

const ROOT: &str = ".deployment-backups";
/// Backups the app makes by itself are thinned out to this many per database and reason. Those
/// a person asked for are only removed by a person.
pub(super) const KEEP: usize = 10;

pub use super::engines::Kind;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Database {
    pub service: String,
    pub name: String,
    pub kind: Kind,
    #[serde(skip)]
    pub container: String,
}

#[derive(Debug, Default)]
pub struct Found {
    pub databases: Vec<Database>,
    /// Data that is there and cannot be backed up, with the reason.
    pub not_covered: Vec<String>,
}

impl Found {
    /// Takes in what an engine's `list` printed. Returns whether it can be written to.
    pub(super) fn add(&mut self, server: &Database, names: &str) -> Result<bool, String> {
        let mut primary = true;
        for line in names.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if line == REPLICA {
                primary = false;
            } else if let Some(file) = line.strip_prefix(NO_TOOL) {
                self.not_covered.push(format!("{}: SQLite file {file}. The image has none of sqlite3, python3, php to read it with.", server.service));
            } else {
                self.databases.push(Database { name: checked("database", line)?.to_string(), ..server.clone() });
            }
        }
        Ok(primary)
    }
}

/// Databases that are known, and that this app cannot back up.
pub(super) fn not_supported(image: &str) -> Option<&'static str> {
    const NAMES: [(&str, &str); 9] = [
        ("mssql", "SQL Server"),
        ("azure-sql", "SQL Server"),
        ("oracle", "Oracle"),
        ("elasticsearch", "Elasticsearch"),
        ("opensearch", "OpenSearch"),
        ("clickhouse", "ClickHouse"),
        ("influxdb", "InfluxDB"),
        ("cassandra", "Cassandra"),
        ("neo4j", "Neo4j"),
    ];
    NAMES.iter().find(|(part, _)| image.contains(part)).map(|(_, name)| *name)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reason {
    Manual,
    BeforeDeploy,
    BeforeRestore,
    Schedule,
}

impl Reason {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Reason::Manual => "manual",
            Reason::BeforeDeploy => "deploy",
            Reason::BeforeRestore => "restore",
            Reason::Schedule => "schedule",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Backup {
    pub service: String,
    pub database: String,
    pub file: String,
    /// On the server, for a download.
    pub path: String,
    pub at: String,
    /// `manual`, `schedule`, `deploy` (before one) or `restore` (before one)
    pub reason: String,
    pub bytes: u64,
    /// False for one that is only left as a copy.
    pub on_server: bool,
    pub copied: bool,
}

impl Backup {
    pub fn same_as(&self, other: &Backup) -> bool {
        self.file == other.file && self.service == other.service && self.database == other.database
    }
}

/// A name that is safe as a folder and inside a command.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub(super) fn checked<'a>(what: &str, name: &'a str) -> Result<&'a str, String> {
    if plain(name) {
        Ok(name)
    } else {
        Err(format!("The {what} name '{name}' has characters that backups do not support"))
    }
}

/// Milliseconds: the backup made before a restore must never replace the one being restored.
pub(super) fn file_name(kind: Kind, reason: Reason) -> String {
    format!("{}-{}.{}", chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ"), reason.as_str(), kind.engine().extension)
}

/// `20261226T101530123Z-manual.dump` → time and reason.
fn parse_file(file: &str) -> Option<(String, String)> {
    let stem = engines::ALL.iter().find_map(|kind| file.strip_suffix(kind.engine().extension)?.strip_suffix('.'))?;
    let (at, reason) = stem.split_once('-')?;
    let at = chrono::NaiveDateTime::parse_from_str(at, "%Y%m%dT%H%M%S%3fZ").ok()?.and_utc();
    matches!(reason, "manual" | "schedule" | "deploy" | "restore").then(|| (at.to_rfc3339(), reason.to_string()))
}

/// Projects and clusters with a backup or a restore going on, in this app.
fn busy_projects() -> &'static Mutex<HashSet<String>> {
    static BUSY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    BUSY.get_or_init(Default::default)
}

pub struct Busy(String);

impl Busy {
    pub fn start(project_id: &str) -> Result<Self, String> {
        let mut busy = busy_projects().lock().map_err(|e| e.to_string())?;
        if !busy.insert(project_id.to_string()) {
            return Err("A backup or a restore is already running here".to_string());
        }
        Ok(Self(project_id.to_string()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        if let Ok(mut busy) = busy_projects().lock() {
            busy.remove(&self.0);
        }
    }
}

/// Any project at all.
pub fn any_busy() -> bool {
    busy_projects().lock().is_ok_and(|busy| !busy.is_empty())
}

pub fn is_busy(project_id: &str) -> bool {
    busy_projects().lock().is_ok_and(|busy| busy.contains(project_id))
}

pub(super) async fn run(session: &SshSession, script: &str) -> Result<String, String> {
    let output = session
        .execute_full(&format!("sh -c {}", shell_quote(script)))
        .await
        .map_err(|e| e.to_string())?;
    if output.status == 0 {
        return Ok(output.stdout);
    }
    let error = output.stderr.trim();
    // The end says what went wrong; a long dump can warn a lot before it.
    let start = error.char_indices().rev().nth(1500).map_or(0, |(index, _)| index);
    Err(if error.is_empty() { format!("Exit code {}", output.status) } else { error[start..].to_string() })
}

/// `docker exec` of an engine's script in a database's container.
fn inside(database: &Database, stdin: bool, script: &str) -> String {
    let container = shell_quote(&database.container);
    // Redis gets its password mostly on its command line, which the container itself cannot read.
    // It goes from one variable to the other, so that no other user of the server sees it.
    let (find_password, pass) = match database.kind {
        Kind::Redis => (
            format!(
                "PANEL_PASSWORD=$(docker inspect --format '{{{{range .Config.Entrypoint}}}}{{{{println .}}}}{{{{end}}}}{{{{range .Config.Cmd}}}}{{{{println .}}}}{{{{end}}}}' {container} | tr ' ' '\\n' | tr -d \"\\\"'\" | grep -x -A1 -e --requirepass | tail -n 1) "
            ),
            "-e PANEL_PASSWORD ",
        ),
        _ => (String::new(), ""),
    };
    format!(
        "{find_password}docker exec {}{pass}{container} sh -c {} sh {}",
        if stdin { "-i " } else { "" },
        shell_quote(script),
        shell_quote(&database.name),
    )
}

/// The variables of the project are named as the deploy names them, or Compose could refuse to
/// read a file that needs one.
fn list_containers_script(project: &Project) -> String {
    let default_env = match project.compose_file.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/.env"),
        None => ".env".to_string(),
    };
    format!(
        r#"cd {path} || exit 1
ids=$(docker compose $([ -f {default_env} ] && echo "--env-file {default_env}") $([ -f {ENV_FILE} ] && echo "--env-file {ENV_FILE}") -f {file} ps -q) || exit 1
for id in $ids; do
  service=$(docker inspect --format '{{{{index .Config.Labels "com.docker.compose.service"}}}}' "$id") || exit 1
  names=$(docker inspect --format '{{{{range .Config.Env}}}}{{{{println .}}}}{{{{end}}}}' "$id" | cut -d= -f1 | grep -x '[A-Z][A-Z0-9_]*')
  echo "$id $service $(docker inspect --format '{{{{.Config.Image}}}}' "$id") "$names
done"#,
        path = project.deploy_path,
        file = project.compose_file,
    )
}

/// The databases in the running containers of a project, found by what the official images (and
/// those built on them) set. In all other containers it looks for SQLite files.
pub async fn find(session: &SshSession, project: &Project) -> Result<Found, String> {
    let containers = run(session, &list_containers_script(project)).await?;
    let mut found = Found::default();
    let mut seen = HashSet::new();
    for line in containers.lines() {
        let mut fields = line.split_whitespace();
        let (Some(container), Some(service), Some(image)) = (fields.next(), fields.next(), fields.next()) else { continue };
        // More containers of one service are copies, not more data.
        if !seen.insert(service) {
            continue;
        }
        let known = engines::of_variables(fields);
        if let (None, Some(name)) = (known, not_supported(image)) {
            found.not_covered.push(format!("{service}: {name} is not supported"));
            continue;
        }
        let kind = known.unwrap_or(Kind::Sqlite);
        let server = Database { service: service.to_string(), name: String::new(), kind, container: container.to_string() };
        match (run(session, &inside(&server, false, &kind.engine().list())).await, kind) {
            (Ok(names), _) => {
                checked("service", service)?;
                found.add(&server, &names)?;
            }
            (Err(e), Kind::Postgres | Kind::Mysql) => return Err(format!("Cannot list the databases of {service}: {e}")),
            // Not every container has a shell.
            (Err(_), Kind::Sqlite) => {}
            // Often only a cache: no reason to stop a deploy, but said.
            (Err(e), _) => found.not_covered.push(format!("{service}: {e}")),
        }
    }
    Ok(found)
}

pub async fn databases(session: &SshSession, project: &Project) -> Result<Vec<Database>, String> {
    find(session, project).await.map(|found| found.databases)
}

pub(super) fn folder(project_id: &str, service: &str, database: &str) -> String {
    format!("\"$HOME\"/{ROOT}/{project_id}/{service}/{database}")
}

/// Writes one backup and returns its file name. It only gets its name once it is complete.
pub async fn dump(session: &SshSession, project_id: &str, database: &Database, reason: Reason) -> Result<String, String> {
    let project_id = checked("project", project_id)?;
    let file = file_name(database.kind, reason);
    let engine = database.kind.engine();
    let make = format!(
        "{} > {file}.part && {} < {file}.part > /dev/null",
        inside(database, false, &engine.dump()),
        inside(database, true, &engine.check()),
    );
    let script = format!(
        "umask 077; mkdir -p {folder} && cd {folder} && [ ! -e {file} ] || exit 1\nif {make}; then mv {file}.part {file} || exit 1; else rm -f {file}.part; exit 1; fi",
        folder = folder(project_id, &database.service, &database.name),
    );
    run(session, &script)
        .await
        .map_err(|e| format!("Backup of {} ({}) failed: {e}", database.name, database.service))?;
    Ok(file)
}

/// Removes the oldest of the backups the app made by itself for this reason.
pub(super) async fn thin_out(session: &SshSession, project_id: &str, database: &Database, reason: Reason) {
    let script = format!(
        "cd {} && ls -1 | grep -- '-{}\\.' | grep -v 'part$' | sort -r | tail -n +{} | while read -r old; do rm -f -- \"$old\"; done",
        folder(project_id, &database.service, &database.name),
        reason.as_str(),
        KEEP + 1
    );
    // Too many old backups are no reason to fail.
    let _ = run(session, &script).await;
}

/// Backs up every database of the project.
pub async fn dump_all(session: &SshSession, project: &Project, reason: Reason) -> Result<Found, String> {
    let found = find(session, project).await?;
    for database in &found.databases {
        dump(session, &project.id, database, reason).await?;
        if reason != Reason::Manual {
            thin_out(session, &project.id, database, reason).await;
        }
    }
    Ok(found)
}

pub(super) fn parse_list(output: &str) -> Vec<Backup> {
    let mut lines = output.lines();
    let Some(root) = lines.next() else { return Vec::new() };
    let mut backups: Vec<Backup> = lines
        .filter_map(|line| {
            let (bytes, path) = line.split_once(' ')?;
            let path = path.strip_prefix("./")?;
            let parts: Vec<&str> = path.split('/').collect();
            let [service, database, file] = parts[..] else { return None };
            let (at, reason) = parse_file(file)?;
            Some(Backup {
                service: service.to_string(),
                database: database.to_string(),
                file: file.to_string(),
                path: format!("{root}/{path}"),
                at,
                reason,
                bytes: bytes.parse().ok()?,
                on_server: true,
                copied: false,
            })
        })
        .collect();
    sort(&mut backups);
    backups
}

pub(super) fn sort(backups: &mut [Backup]) {
    backups.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
}

/// Newest first.
pub async fn list(session: &SshSession, project_id: &str) -> Result<Vec<Backup>, String> {
    let project_id = checked("project", project_id)?;
    let output = run(
        session,
        &format!(
            "cd \"$HOME\"/{ROOT}/{project_id} 2>/dev/null || exit 0\npwd\nfind . -type f ! -name '*.part' -exec stat -c '%s %n' {{}} +"
        ),
    )
    .await?;
    Ok(parse_list(&output))
}

/// Where a backup is under the folder of all backups, once every part of it was checked.
pub(super) fn relative(project_id: &str, service: &str, database: &str, file: &str) -> Result<String, String> {
    checked("project", project_id)?;
    checked("service", service)?;
    checked("database", database)?;
    if !plain(file) || parse_file(file).is_none() {
        return Err(format!("'{file}' is not a backup"));
    }
    Ok(format!("{project_id}/{service}/{database}/{file}"))
}

/// The backup as a path the shell can use.
pub(super) fn backup_path(project_id: &str, service: &str, database: &str, file: &str) -> Result<String, String> {
    Ok(format!("\"$HOME\"/{ROOT}/{}", relative(project_id, service, database, file)?))
}

pub async fn delete(session: &SshSession, project_id: &str, service: &str, database: &str, file: &str) -> Result<(), String> {
    let path = backup_path(project_id, service, database, file)?;
    run(session, &format!("rm -- {path}")).await.map(|_| ())
}

/// Whether the backup is whole, and can go into this database.
async fn check(session: &SshSession, project_id: &str, database: &Database, file: &str) -> Result<(), String> {
    let path = backup_path(project_id, &database.service, &database.name, file)?;
    let engine = database.kind.engine();
    if !file.ends_with(&format!(".{}", engine.extension)) {
        return Err("The backup is of another kind of database".to_string());
    }
    run(session, &format!("{} < {path} > /dev/null", inside(database, true, &engine.check()))).await.map(|_| ())
}

async fn load(session: &SshSession, project_id: &str, database: &Database, file: &str) -> Result<(), String> {
    let path = backup_path(project_id, &database.service, &database.name, file)?;
    run(session, &format!("{} < {path} > /dev/null", inside(database, true, &database.kind.engine().restore()))).await.map(|_| ())
}

pub(super) fn nothing_changed(error: String) -> String {
    format!("Nothing was changed. {error}")
}

/// What to say after a failed restore, once the state from before it was loaded again, or not.
pub(super) fn put_back(name: &str, before: &str, error: String, again: Result<(), String>) -> String {
    match again {
        Ok(()) => format!("The restore failed and {name} was put back as it was. {error}"),
        Err(second) => format!(
            "The restore failed, and putting {name} back failed too. The database may be incomplete. \
             Its last good state is the backup {before}.\n{error}\n{second}"
        ),
    }
}

/// Puts a database back to a backup. What it holds now is backed up first; returns that file.
pub async fn restore(
    session: &SshSession,
    project: &Project,
    service: &str,
    name: &str,
    file: &str,
) -> Result<String, String> {
    let path = backup_path(&project.id, service, name, file)?;
    run(session, &format!("[ -s {path} ] || {{ echo 'The backup is no longer on the server' >&2; exit 1; }}")).await?;
    let database = databases(session, project)
        .await?
        .into_iter()
        .find(|d| d.service == service && d.name == name)
        .ok_or_else(|| format!("No running container of {service} has a database {name}"))?;
    check(session, &project.id, &database, file).await.map_err(nothing_changed)?;
    let before = dump(session, &project.id, &database, Reason::BeforeRestore).await?;
    let Err(error) = load(session, &project.id, &database, file).await else {
        // Not earlier: the backup being restored may be one of the oldest.
        thin_out(session, &project.id, &database, Reason::BeforeRestore).await;
        return Ok(before);
    };
    if database.kind.engine().all_or_nothing {
        return Err(nothing_changed(error));
    }
    // It may be half filled now, so it goes back to what it was a moment ago.
    Err(put_back(name, &before, error, load(session, &project.id, &database, &before).await))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_backups_are_listed() {
        let list = parse_list(
            "/root/.deployment-backups/p\n120 ./db/shop/20261226T101530123Z-manual.dump\n7 ./db/shop/.restore.abc/all.sql\n\
             9 ./db/shop/notes.txt\n300 ./sql/app/20261227T101530123Z-deploy.sql.gz\n",
        );
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].service.as_str(), list[0].reason.as_str()), ("sql", "deploy"));
        assert_eq!(list[1].path, "/root/.deployment-backups/p/db/shop/20261226T101530123Z-manual.dump");
        assert_eq!(list[1].at, "2026-12-26T10:15:30.123+00:00");
        assert!(parse_list("").is_empty());
    }

    #[test]
    fn a_path_cannot_leave_the_backup_folder() {
        let file = "20261226T101530123Z-manual.dump";
        assert!(backup_path("p", "db", "shop", file).is_ok());
        for (service, database, file) in [
            ("..", "shop", file),
            ("db", "a/b", file),
            ("db", "$(id)", file),
            ("db", "shop", "../../x.dump"),
            ("db", "shop", "20261226T101530123Z-manual.dump; rm x"),
            ("db", "shop", ".bashrc"),
        ] {
            assert!(backup_path("p", service, database, file).is_err(), "{service} {database} {file}");
        }
    }

    #[test]
    fn one_thing_at_a_time_per_project() {
        let first = Busy::start("busy-test").unwrap();
        assert!(Busy::start("busy-test").is_err() && is_busy("busy-test"));
        drop(first);
        assert!(!is_busy("busy-test"));
    }
}
