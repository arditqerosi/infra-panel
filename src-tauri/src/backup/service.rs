use crate::project::env::ENV_FILE;
use crate::project::model::Project;
use crate::ssh::{shell_quote, SshSession};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

const ROOT: &str = ".deployment-backups";
/// Backups the app makes by itself are thinned out to this many per database and reason. Those
/// a person asked for are only removed by a person.
const KEEP: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Postgres,
    Mysql,
}

impl Kind {
    fn extension(self) -> &'static str {
        match self {
            Kind::Postgres => "dump",
            Kind::Mysql => "sql.gz",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Database {
    pub service: String,
    pub name: String,
    pub kind: Kind,
    #[serde(skip)]
    pub container: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reason {
    Manual,
    BeforeDeploy,
    BeforeRestore,
    Schedule,
}

impl Reason {
    fn as_str(self) -> &'static str {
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

/// `20261226T101530123Z-manual.dump` → time and reason.
fn parse_file(file: &str) -> Option<(String, String)> {
    let stem = file.strip_suffix(".dump").or_else(|| file.strip_suffix(".sql.gz"))?;
    let (at, reason) = stem.split_once('-')?;
    let at = chrono::NaiveDateTime::parse_from_str(at, "%Y%m%dT%H%M%S%3fZ").ok()?.and_utc();
    matches!(reason, "manual" | "schedule" | "deploy" | "restore").then(|| (at.to_rfc3339(), reason.to_string()))
}

/// Projects with a backup or a restore going on, in this app.
fn busy_projects() -> &'static Mutex<HashSet<String>> {
    static BUSY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    BUSY.get_or_init(Default::default)
}

pub struct Busy(String);

impl Busy {
    pub fn start(project_id: &str) -> Result<Self, String> {
        let mut busy = busy_projects().lock().map_err(|e| e.to_string())?;
        if !busy.insert(project_id.to_string()) {
            return Err("A backup or a restore of this project is already running".to_string());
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

/// Sets the user and password the image was started with, for its own client programs.
const POSTGRES_LOGIN: &str = r#"PGUSER="${POSTGRES_USER:-$(cat "${POSTGRES_USER_FILE:-/dev/null}")}"; export PGUSER="${PGUSER:-postgres}"
export PGPASSWORD="${POSTGRES_PASSWORD:-$(cat "${POSTGRES_PASSWORD_FILE:-/dev/null}")}"
"#;

const MYSQL_LOGIN: &str = r#"file() { cat "${1:-/dev/null}"; }
p="${MARIADB_ROOT_PASSWORD:-${MYSQL_ROOT_PASSWORD:-$(file "${MARIADB_ROOT_PASSWORD_FILE:-$MYSQL_ROOT_PASSWORD_FILE}")}}"; u=root
if [ -z "$p$MYSQL_ALLOW_EMPTY_PASSWORD$MARIADB_ALLOW_EMPTY_ROOT_PASSWORD" ]; then
  u="${MARIADB_USER:-$MYSQL_USER}"; p="${MARIADB_PASSWORD:-${MYSQL_PASSWORD:-$(file "${MARIADB_PASSWORD_FILE:-$MYSQL_PASSWORD_FILE}")}}"
fi
export MYSQL_PWD="$p"
client=$(command -v mariadb || command -v mysql); dump=$(command -v mariadb-dump || command -v mysqldump)
"#;

/// `docker exec` of a script in a database's container. `$1` in it is the database.
fn inside(database: &Database, stdin: bool, script: &str) -> String {
    let login = match database.kind {
        Kind::Postgres => POSTGRES_LOGIN,
        Kind::Mysql => MYSQL_LOGIN,
    };
    format!(
        "docker exec {}{} sh -c {} sh {}",
        if stdin { "-i " } else { "" },
        shell_quote(&database.container),
        shell_quote(&format!("{login}{script}")),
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
  names=$(docker inspect --format '{{{{range .Config.Env}}}}{{{{println .}}}}{{{{end}}}}' "$id" | cut -d= -f1)
  case " $(echo $names) " in
    *" PGDATA "*) echo "$id postgres $service";;
    *" MYSQL_MAJOR "*|*" MARIADB_VERSION "*|*" MARIADB_MAJOR "*) echo "$id mysql $service";;
  esac
done"#,
        path = project.deploy_path,
        file = project.compose_file,
    )
}

/// The databases in the running containers of a project, found by what the official images (and
/// those built on them) set.
pub async fn databases(session: &SshSession, project: &Project) -> Result<Vec<Database>, String> {
    let containers = run(session, &list_containers_script(project)).await?;
    let mut found: Vec<Database> = Vec::new();
    for line in containers.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [container, kind, service] = fields[..] else { continue };
        let kind = if kind == "postgres" { Kind::Postgres } else { Kind::Mysql };
        // More containers of one service are copies, not more data.
        if found.iter().any(|d| d.service == service) {
            continue;
        }
        let server = Database {
            service: checked("service", service)?.to_string(),
            name: String::new(),
            kind,
            container: container.to_string(),
        };
        let query = match kind {
            Kind::Postgres => {
                r#"exec psql -X -At -d "${POSTGRES_DB:-$PGUSER}" -c "SELECT datname FROM pg_database WHERE datallowconn AND NOT datistemplate AND (datname <> 'postgres' OR datname = current_database()) ORDER BY 1""#
            }
            Kind::Mysql => {
                r#"exec "$client" -u "$u" -N -B -e "SELECT schema_name FROM information_schema.schemata WHERE schema_name NOT IN ('information_schema','performance_schema','mysql','sys') ORDER BY 1""#
            }
        };
        let names = run(session, &inside(&server, false, query))
            .await
            .map_err(|e| format!("Cannot list the databases of {service}: {e}"))?;
        for name in names.lines().filter(|l| !l.is_empty()) {
            found.push(Database { name: checked("database", name)?.to_string(), ..server.clone() });
        }
    }
    Ok(found)
}

pub(super) fn folder(project_id: &str, service: &str, database: &str) -> String {
    format!("\"$HOME\"/{ROOT}/{project_id}/{service}/{database}")
}

/// Writes one backup and returns its file name. It only gets its name once it is complete.
pub async fn dump(session: &SshSession, project_id: &str, database: &Database, reason: Reason) -> Result<String, String> {
    let project_id = checked("project", project_id)?;
    // Milliseconds: the backup made before a restore must never replace the one being restored.
    let at = chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ");
    let file = format!("{at}-{}.{}", reason.as_str(), database.kind.extension());
    let make = match database.kind {
        // Reading the list back proves that the file is a whole archive.
        Kind::Postgres => format!(
            "{} > {file}.part && {} < {file}.part > /dev/null",
            inside(database, false, r#"exec pg_dump -Fc -d "$1""#),
            inside(database, true, "exec pg_restore -l"),
        ),
        Kind::Mysql => format!(
            "{} > {file}.sql.part && tail -c 300 {file}.sql.part | grep -q 'Dump completed' && gzip -c {file}.sql.part > {file}.part && rm -f {file}.sql.part",
            inside(
                database,
                false,
                r#"gtid=; "$dump" --help 2>/dev/null | grep -q set-gtid-purged && gtid=--set-gtid-purged=OFF
exec "$dump" -u "$u" $gtid --single-transaction --no-tablespaces --routines --events --hex-blob --default-character-set=utf8mb4 "$1""#,
            ),
        ),
    };
    let script = format!(
        "umask 077; mkdir -p {folder} && cd {folder} && [ ! -e {file} ] || exit 1\nif {make}; then mv {file}.part {file} || exit 1; else rm -f {file}.part {file}.sql.part; exit 1; fi",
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

/// Backs up every database of the project. Returns what was backed up.
pub async fn dump_all(session: &SshSession, project: &Project, reason: Reason) -> Result<Vec<Database>, String> {
    let databases = databases(session, project).await?;
    for database in &databases {
        dump(session, &project.id, database, reason).await?;
        if reason != Reason::Manual {
            thin_out(session, &project.id, database, reason).await;
        }
    }
    Ok(databases)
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

/// Empties the database inside the transaction that fills it again. The database itself stays,
/// with its owner, settings and grants.
const POSTGRES_EMPTY: &str = r#"BEGIN;
SET LOCAL lock_timeout = '30s';
DO $panel$
DECLARE item record;
BEGIN
  FOR item IN SELECT pubname AS name FROM pg_catalog.pg_publication LOOP
    EXECUTE pg_catalog.format('DROP PUBLICATION %I', item.name);
  END LOOP;
  FOR item IN SELECT extname AS name FROM pg_catalog.pg_extension WHERE extname <> 'plpgsql' LOOP
    EXECUTE pg_catalog.format('DROP EXTENSION IF EXISTS %I CASCADE', item.name);
  END LOOP;
  FOR item IN SELECT evtname AS name FROM pg_catalog.pg_event_trigger LOOP
    EXECUTE pg_catalog.format('DROP EVENT TRIGGER %I', item.name);
  END LOOP;
  FOR item IN SELECT nspname AS name FROM pg_catalog.pg_namespace WHERE nspname !~ '^pg_' AND nspname <> 'information_schema' LOOP
    EXECUTE pg_catalog.format('DROP SCHEMA IF EXISTS %I CASCADE', item.name);
  END LOOP;
  PERFORM pg_catalog.lo_unlink(oid) FROM pg_catalog.pg_largeobject_metadata;
  CREATE SCHEMA public;
  COMMENT ON SCHEMA public IS 'standard public schema';
  IF pg_catalog.current_setting('server_version_num')::int >= 150000 THEN
    ALTER SCHEMA public OWNER TO pg_database_owner;
    GRANT USAGE ON SCHEMA public TO PUBLIC;
  ELSE
    GRANT ALL ON SCHEMA public TO PUBLIC;
  END IF;
END $panel$;
"#;

/// One transaction with its COMMIT as the last line of the file: a wrong statement, a full disk
/// or a lost connection all leave the database as it was.
fn postgres_restore_script(database: &Database, path: &str, work: &str) -> String {
    format!(
        r#"umask 077; work=$(mktemp -d {work}/.restore.XXXXXX) || exit 1
trap 'rm -rf "$work"' EXIT
{to_sql} < {path} > "$work/data.sql" || exit 1
{{ printf '%s' {empty}; cat "$work/data.sql" && printf '\nCOMMIT;\n'; }} > "$work/all.sql" || exit 1
{apply} < "$work/all.sql" > /dev/null"#,
        to_sql = inside(database, true, "exec pg_restore -f /dev/stdout"),
        empty = shell_quote(POSTGRES_EMPTY),
        apply = inside(database, true, r#"exec psql -X -q -v ON_ERROR_STOP=1 -d "$1""#),
    )
}

/// MySQL cannot undo a DROP, so the file is checked to be whole before anything is dropped.
fn mysql_restore_script(database: &Database, path: &str, work: &str) -> String {
    format!(
        r#"umask 077; work=$(mktemp -d {work}/.restore.XXXXXX) || exit 1
trap 'rm -rf "$work"' EXIT
gzip -dc {path} > "$work/all.sql" || exit 1
tail -c 300 "$work/all.sql" | grep -q 'Dump completed' || {{ echo 'The backup is not complete' >&2; exit 1; }}
{recreate} || exit 1
{apply} < "$work/all.sql" > /dev/null"#,
        recreate = inside(
            database,
            false,
            r#"like=$("$client" -u "$u" -N -B -e "SELECT CONCAT('CHARACTER SET ', default_character_set_name, ' COLLATE ', default_collation_name) FROM information_schema.schemata WHERE schema_name = '$1'") && [ -n "$like" ] || exit 1
exec "$client" -u "$u" -e "SET SESSION lock_wait_timeout = 30; DROP DATABASE \`$1\`; CREATE DATABASE \`$1\` $like""#,
        ),
        apply = inside(
            database,
            true,
            r#"exec "$client" -u "$u" --default-character-set=utf8mb4 "$1""#,
        ),
    )
}

async fn load(session: &SshSession, project_id: &str, database: &Database, file: &str) -> Result<(), String> {
    let path = backup_path(project_id, &database.service, &database.name, file)?;
    if !file.ends_with(database.kind.extension()) {
        return Err("The backup is of another kind of database".to_string());
    }
    let work = folder(project_id, &database.service, &database.name);
    let script = match database.kind {
        Kind::Postgres => postgres_restore_script(database, &path, &work),
        Kind::Mysql => mysql_restore_script(database, &path, &work),
    };
    run(session, &script).await.map(|_| ())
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
    let before = dump(session, &project.id, &database, Reason::BeforeRestore).await?;
    let Err(error) = load(session, &project.id, &database, file).await else {
        // Not earlier: the backup being restored may be one of the oldest.
        thin_out(session, &project.id, &database, Reason::BeforeRestore).await;
        return Ok(before);
    };
    match database.kind {
        Kind::Postgres => Err(format!("Nothing was changed. {error}")),
        // It may be half filled now, so it goes back to what it was a moment ago.
        Kind::Mysql => match load(session, &project.id, &database, &before).await {
            Ok(()) => Err(format!("The restore failed and {name} was put back as it was. {error}")),
            Err(second) => Err(format!(
                "The restore failed, and putting {name} back failed too. The database may be incomplete. \
                 Its last good state is the backup {before}.\n{error}\n{second}"
            )),
        },
    }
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
