//! What to run inside a container, for each kind of database. Where it runs is not known here:
//! `service` uses `docker exec` on a server, `cluster` an exec in a pod.
//!
//! Each script is `sh`, starts with the engine's `login`, and gets the database's name as `$1`.
//! A backup leaves through stdout and comes back through stdin, in the form it is stored in.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Postgres,
    Mysql,
    Mongo,
    Redis,
    Sqlite,
}

pub struct Engine {
    /// Of a stored backup. No two engines have the same, and none ends in another.
    pub extension: &'static str,
    /// Variables that the official images, and those built on them, set. One is enough.
    marks: &'static [&'static str],
    login: &'static str,
    /// Prints the names, and `REPLICA` first when this copy of the data cannot be written to.
    list: &'static str,
    dump: &'static str,
    /// Reads a whole backup and changes nothing. It fails if the backup cannot be restored here.
    check: &'static str,
    restore: &'static str,
    /// A restore that fails leaves the database as it was.
    pub all_or_nothing: bool,
}

pub const REPLICA: &str = "#replica";
/// A SQLite file in a container that has nothing to read it with.
pub const NO_TOOL: &str = "#no-tool ";

impl Kind {
    pub fn engine(self) -> &'static Engine {
        match self {
            Kind::Postgres => &POSTGRES,
            Kind::Mysql => &MYSQL,
            Kind::Mongo => &MONGO,
            Kind::Redis => &REDIS,
            Kind::Sqlite => &SQLITE,
        }
    }
}

pub const ALL: [Kind; 5] = [Kind::Postgres, Kind::Mysql, Kind::Mongo, Kind::Redis, Kind::Sqlite];

/// By the names of the variables in a container. SQLite is a file and has no such mark.
pub fn of_variables<'a>(names: impl Iterator<Item = &'a str>) -> Option<Kind> {
    let names: Vec<&str> = names.collect();
    ALL.into_iter().find(|kind| kind.engine().marks.iter().any(|mark| names.contains(mark)))
}

impl Engine {
    pub fn marks(&self) -> &'static [&'static str] {
        self.marks
    }

    pub fn list(&self) -> String {
        format!("{}{}", self.login, self.list)
    }

    pub fn dump(&self) -> String {
        format!("{}{}", self.login, self.dump)
    }

    pub fn check(&self) -> String {
        format!("{}{}", self.login, self.check)
    }

    pub fn restore(&self) -> String {
        format!("{}{}", self.login, self.restore)
    }
}

/// Sets the user and password the image was started with, for its own client programs.
const POSTGRES: Engine = Engine {
    extension: "dump",
    marks: &["PGDATA"],
    login: r#"PGUSER="${POSTGRES_USER:-$(cat "${POSTGRES_USER_FILE:-/dev/null}")}"; export PGUSER="${PGUSER:-postgres}"
export PGPASSWORD="${POSTGRES_PASSWORD:-$(cat "${POSTGRES_PASSWORD_FILE:-/dev/null}")}"
"#,
    list: r##"sql() { psql -X -At -v ON_ERROR_STOP=1 -d "${POSTGRES_DB:-$PGUSER}" -c "$1"; }
[ "$(sql 'SELECT pg_is_in_recovery()')" = t ] && echo '#replica'
sql "SELECT datname FROM pg_database WHERE datallowconn AND NOT datistemplate AND (datname <> 'postgres' OR datname = current_database()) ORDER BY 1""##,
    dump: r#"exec pg_dump -Fc -d "$1""#,
    check: "exec pg_restore -f /dev/null",
    // Empties the database inside the transaction that fills it again. The database itself stays,
    // with its owner, settings and grants. COMMIT is the last line, and only comes once the whole
    // backup was read: a wrong statement, a full disk or a lost connection all undo everything.
    // `\.` ends a table that was cut off, or the complaint after it could pass for one more row.
    restore: r#"{ cat <<'PANEL_SQL'
BEGIN;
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
PANEL_SQL
if pg_restore -f /dev/stdout; then printf '\nCOMMIT;\n'; else printf '\n\\.\nthe backup cannot be read;\n'; fi
} | psql -X -q -v ON_ERROR_STOP=1 -d "$1" >/dev/null"#,
    all_or_nothing: true,
};

/// MySQL and MariaDB.
const MYSQL: Engine = Engine {
    extension: "sql.gz",
    marks: &["MYSQL_MAJOR", "MARIADB_VERSION", "MARIADB_MAJOR"],
    login: r#"file() { cat "${1:-/dev/null}"; }
p="${MARIADB_ROOT_PASSWORD:-${MYSQL_ROOT_PASSWORD:-$(file "${MARIADB_ROOT_PASSWORD_FILE:-$MYSQL_ROOT_PASSWORD_FILE}")}}"; u=root
if [ -z "$p$MYSQL_ALLOW_EMPTY_PASSWORD$MARIADB_ALLOW_EMPTY_ROOT_PASSWORD" ]; then
  u="${MARIADB_USER:-$MYSQL_USER}"; p="${MARIADB_PASSWORD:-${MYSQL_PASSWORD:-$(file "${MARIADB_PASSWORD_FILE:-$MYSQL_PASSWORD_FILE}")}}"
fi
export MYSQL_PWD="$p"
client=$(command -v mariadb || command -v mysql); dump=$(command -v mariadb-dump || command -v mysqldump)
"#,
    list: r##"[ "$("$client" -u "$u" -N -B -e 'SELECT @@global.read_only')" = 1 ] && echo '#replica'
exec "$client" -u "$u" -N -B -e "SELECT schema_name FROM information_schema.schemata WHERE schema_name NOT IN ('information_schema','performance_schema','mysql','sys') ORDER BY 1""##,
    // The exit code of the dump takes the way around the pipe.
    dump: r#"gtid=; "$dump" --help 2>/dev/null | grep -q set-gtid-purged && gtid=--set-gtid-purged=OFF
exec 3>&1
code=$({ { "$dump" -u "$u" $gtid --single-transaction --no-tablespaces --routines --events --hex-blob --default-character-set=utf8mb4 "$1"; echo $? >&4; } | gzip -c >&3; } 4>&1)
exit "${code:-1}""#,
    check: r#"gzip -dc | tail -c 300 | grep -q 'Dump completed' || { echo 'The backup is not complete' >&2; exit 1; }"#,
    // MySQL cannot undo a DROP, so this only runs on a backup that was checked.
    restore: r#"like=$("$client" -u "$u" -N -B -e "SELECT CONCAT('CHARACTER SET ', default_character_set_name, ' COLLATE ', default_collation_name) FROM information_schema.schemata WHERE schema_name = '$1'") && [ -n "$like" ] || exit 1
"$client" -u "$u" -e "SET SESSION lock_wait_timeout = 30; DROP DATABASE \`$1\`; CREATE DATABASE \`$1\` $like" || exit 1
gzip -dc | "$client" -u "$u" --default-character-set=utf8mb4 "$1" >/dev/null"#,
    all_or_nothing: false,
};

/// A folder in the container that is gone afterwards, for the tools that need a file.
macro_rules! work {
    () => {
        r#"umask 077; work=$(mktemp -d "${TMPDIR:-/tmp}/panel.XXXXXX") || exit 1
trap 'rm -rf "$work"' EXIT; trap 'exit 1' HUP INT TERM
"#
    };
}

/// The password goes to the tools in a file and to the shell in a variable: a command line can be
/// read by every process of the container.
const MONGO: Engine = Engine {
    extension: "archive.gz",
    marks: &["MONGO_VERSION", "MONGO_MAJOR"],
    login: concat!(
        work!(),
        r#"U="${MONGO_INITDB_ROOT_USERNAME:-$(cat "${MONGO_INITDB_ROOT_USERNAME_FILE:-/dev/null}")}"
P="${MONGO_INITDB_ROOT_PASSWORD:-$(cat "${MONGO_INITDB_ROOT_PASSWORD_FILE:-/dev/null}")}"; N="$1"; export U P N
command -v mongosh >/dev/null || { echo 'mongosh is missing in this image. MongoDB 5 and newer have it.' >&2; exit 1; }
js() { HOME="$work" mongosh --quiet --norc --eval "if (process.env.U) db.getSiblingDB('admin').auth(process.env.U, process.env.P); $1" </dev/null; }
tool() { t=$1; shift
  if [ -n "$U" ]; then
    printf "password: '%s'\n" "$(printf %s "$P" | sed "s/'/''/g")" > "$work/login"
    set -- --config "$work/login" --username "$U" --authenticationDatabase admin "$@"
  fi
  "$t" --quiet "$@"; }
"#
    ),
    list: r##"js "if (!db.hello().isWritablePrimary) print('#replica'); db.getMongo().setReadPref('secondaryPreferred'); db.adminCommand({ listDatabases: 1, nameOnly: true }).databases.map(d => d.name).filter(n => !['admin', 'local', 'config'].includes(n)).sort().forEach(n => print(n))""##,
    dump: r#"tool mongodump --readPreference secondaryPreferred --db "$1" --archive --gzip"#,
    check: r#"gzip -t || exit 1
[ "$(js 'print(db.hello().isWritablePrimary)')" = true ] || { echo 'This member of the replica set cannot be written to' >&2; exit 1; }"#,
    restore: r#"js 'const gone = db.getSiblingDB(process.env.N).dropDatabase(); if (!gone.ok) quit(1)' >/dev/null || exit 1
tool mongorestore --archive --gzip --stopOnError --nsInclude "$1.*""#,
    all_or_nothing: false,
};

/// Redis and Valkey. `PANEL_PASSWORD` is what the start command gives as `--requirepass`; it can
/// be the name of a variable (`$X`, `${X}`, `$(X)`).
const REDIS: Engine = Engine {
    extension: "rdb.gz",
    marks: &["REDIS_VERSION", "VALKEY_VERSION"],
    login: concat!(
        work!(),
        r#"case "$PANEL_PASSWORD" in '$'*) name=$(printf %s "$PANEL_PASSWORD" | tr -d '${}()'); PANEL_PASSWORD=$(printenv "$name");; esac
p="${PANEL_PASSWORD:-${REDIS_PASSWORD:-${VALKEY_PASSWORD:-$(cat "${REDIS_PASSWORD_FILE:-/dev/null}")}}}"
[ -n "$p" ] && export REDISCLI_AUTH="$p"
cli=$(command -v redis-cli || command -v valkey-cli); server=$(command -v redis-server || command -v valkey-server); look=$(command -v redis-check-rdb || command -v valkey-check-rdb)
answer=$("$cli" ping 2>&1 </dev/null) || { echo "$answer" >&2; exit 1; }
case "$answer" in *PONG) ;; *NOAUTH*|*WRONGPASS*) echo 'It asks for a password that this app cannot find. Set it as REDIS_PASSWORD in the container.' >&2; exit 1;; *) echo "$answer" >&2; exit 1;; esac
info() { "$cli" info "$1" </dev/null | tr -d '\r' | sed -n "s/^$2://p"; }
[ "$(info cluster cluster_enabled)" = 1 ] && { echo 'Redis Cluster spreads its data over many servers. That is not supported.' >&2; exit 1; }
"#
    ),
    list: r##"[ "$(info replication role)" = master ] || echo '#replica'
echo redis"##,
    // In a file first: `redis-cli` mixes its own messages into stdout.
    dump: r#""$cli" --rdb "$work/data" >"$work/log" 2>&1 </dev/null && "$look" "$work/data" >"$work/log" 2>&1 || { cat "$work/log" >&2; exit 1; }
gzip -c "$work/data""#,
    check: r#"gzip -dc > "$work/data" && "$look" "$work/data" >"$work/log" 2>&1 || { cat "$work/log" >&2; exit 1; }
[ "$(info replication role)" = master ] || { echo 'This is a replica. Restore the primary.' >&2; exit 1; }"#,
    // Redis only reads a file when it starts, and not even then if it has an append only file. So
    // a second server loads the backup, and this one becomes its replica for a moment. It takes
    // all of the data before it lets go of its own.
    restore: r#"gzip -dc > "$work/data" || exit 1
set --
for module in $("$cli" module list </dev/null | grep '\.so$'); do set -- "$@" --loadmodule "$module"; done
port=16399; one() { env -u REDISCLI_AUTH "$cli" -h 127.0.0.1 -p $port "$@" 2>/dev/null </dev/null; }
[ -z "$(one ping)" ] || { echo "Port $port is in use" >&2; exit 1; }
"$server" --port $port --bind 127.0.0.1 --dir "$work" --dbfilename data --save '' --appendonly no --databases "$("$cli" config get databases </dev/null | tail -n 1)" "$@" >"$work/log" 2>&1 </dev/null &
second=$!; old=$("$cli" config get masterauth </dev/null | tail -n 1)
back() { "$cli" replicaof no one </dev/null >/dev/null; "$cli" config set masterauth "$old" </dev/null >/dev/null; kill $second 2>/dev/null; wait $second 2>/dev/null; rm -rf "$work"; }
trap back EXIT
until [ "$(one ping)" = PONG ]; do kill -0 $second 2>/dev/null || { tail -n 5 "$work/log" >&2; exit 1; }; sleep 1; done
"$cli" config set masterauth '' </dev/null >/dev/null
[ "$("$cli" replicaof 127.0.0.1 $port </dev/null)" = OK ] || { echo 'It does not take the data of another server' >&2; exit 1; }
tries=0
until [ "$(info replication master_link_status)" = up ]; do
  [ "$(info replication master_sync_in_progress)" = 1 ] || tries=$((tries + 1))
  [ $tries -lt 60 ] || { echo 'It did not take over the data' >&2; exit 1; }
  sleep 1
done"#,
    all_or_nothing: false,
};

/// Files in the mounted folders of any container: elsewhere they would not outlive it. They are
/// read and written through SQLite itself, since a plain copy of an open file can be broken.
const SQLITE: Engine = Engine {
    extension: "sqlite.gz",
    marks: &[],
    login: concat!(
        work!(),
        r#"files() { while read -r _ folder _; do
  case "$folder" in /|/proc*|/sys*|/dev*|/etc/*|/run/*|/var/run/*|/tmp|/tmp/*) continue;; esac
  [ -d "$folder" ] && find "$folder" -xdev -maxdepth 4 -type f \( -name '*.db' -o -name '*.db3' -o -name '*.sqlite' -o -name '*.sqlite3' \) 2>/dev/null
done < /proc/mounts | sort -u | while read -r f; do [ "$(head -c 15 "$f" 2>/dev/null)" = 'SQLite format 3' ] && printf '%s\n' "$f"; done; }
name() { printf %s "${1#/}" | tr / .; }
tool=$(command -v sqlite3 || command -v python3 || command -v php)
file=; [ -z "$1" ] || file=$(files | while read -r f; do [ "$(name "$f")" = "$1" ] && printf '%s\n' "$f"; done | head -n 1)
# From one file to another, and prints `ok` if the new one is sound.
copy() { case "$tool" in
  */sqlite3) "$tool" -cmd '.timeout 30000' "$2" ".restore '$1'" && "$tool" "$2" 'PRAGMA integrity_check';;
  */python3) "$tool" -c 'import sqlite3, sys
a, b = (sqlite3.connect(p, timeout=30) for p in sys.argv[1:])
a.backup(b); print(b.execute("PRAGMA integrity_check").fetchone()[0])' "$1" "$2";;
  */php) "$tool" -r '$a = new SQLite3($argv[1]); $b = new SQLite3($argv[2]); $a->busyTimeout(30000); $b->busyTimeout(30000);
if (!$a->backup($b)) exit(1); echo $b->querySingle("PRAGMA integrity_check"), "\n";' "$1" "$2";;
esac; }
sound() { found=$(copy "$1" "$2") && [ "$found" = ok ] || { echo "${found:-SQLite could not copy it}" >&2; exit 1; }; }
"#
    ),
    list: r##"files | while read -r f; do [ -n "$tool" ] && name "$f" || { printf '#no-tool '; name "$f"; }; echo; done"##,
    dump: r#"[ -n "$file" ] || { echo 'The file is gone' >&2; exit 1; }
case "$tool" in
  */sqlite3) "$tool" -cmd '.timeout 30000' "$file" ".backup '$work/data'" && [ "$("$tool" "$work/data" 'PRAGMA integrity_check')" = ok ] || { echo 'SQLite could not copy it' >&2; exit 1; };;
  *) sound "$file" "$work/data";;
esac
gzip -c "$work/data""#,
    check: r#"[ -n "$file" ] || { echo 'The file is gone' >&2; exit 1; }
gzip -dc > "$work/data" && sound "$work/data" "$work/again""#,
    restore: r#"[ -n "$file" ] || { echo 'The file is gone' >&2; exit 1; }
gzip -dc > "$work/data" && sound "$work/data" "$file""#,
    all_or_nothing: true,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn a_container_is_known_by_its_variables() {
        assert_eq!(of_variables(["PATH", "PGDATA"].into_iter()), Some(Kind::Postgres));
        assert_eq!(of_variables(["VALKEY_VERSION"].into_iter()), Some(Kind::Redis));
        assert_eq!(of_variables(["PATH", "REDIS_URL", "MONGO_URL", "PGHOST"].into_iter()), None);
    }

    #[test]
    fn a_file_belongs_to_one_engine() {
        for a in ALL {
            for b in ALL {
                let file = format!(".{}", a.engine().extension);
                assert_eq!(file.ends_with(&format!(".{}", b.engine().extension)), a == b);
            }
        }
    }

    async fn docker(args: &[&str], input: &[u8]) -> (bool, Vec<u8>, String) {
        let mut child = tokio::process::Command::new("docker")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (mut stdin, input) = (child.stdin.take().unwrap(), input.to_vec());
        tokio::spawn(async move { stdin.write_all(&input).await });
        let out = child.wait_with_output().await.unwrap();
        (out.status.success(), out.stdout, String::from_utf8_lossy(&out.stderr).into())
    }

    struct Case {
        name: &'static str,
        kind: Kind,
        /// After `docker run -d --name …`.
        run: &'static [&'static str],
        database: &'static str,
        /// Shell in the container: fills it, changes it, and prints what it holds.
        fill: &'static str,
        change: &'static str,
        state: &'static str,
    }

    async fn round_trip(case: Case) {
        let container = format!("panel-engine-{}", case.name);
        let engine = case.kind.engine();
        docker(&["rm", "-fv", &container], b"").await;
        let mut run = vec!["run", "-d", "--name", &container];
        run.extend(case.run);
        let started = docker(&run, b"").await;
        assert!(started.0, "{}", started.2);
        let sh = |script: String, input: Vec<u8>| {
            let container = container.clone();
            async move { docker(&["exec", "-i", "-e", "PANEL_PASSWORD=$SECRET", &container, "sh", "-c", &script, "sh", case.database], &input).await }
        };
        let mut filled = (false, Vec::new(), String::new());
        for _ in 0..60 {
            filled = sh(case.fill.into(), vec![]).await;
            if filled.0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        assert!(filled.0, "{}: {}", case.name, filled.2);
        let state = || async {
            let (_, out, err) = sh(case.state.into(), vec![]).await;
            format!("{}{err}", String::from_utf8_lossy(&out))
        };
        let (first, folder) = (state().await, || async { sh("ls -A /tmp".into(), vec![]).await.1 });
        let clean = folder().await;

        let (ok, names, err) = sh(engine.list(), vec![]).await;
        assert!(ok && String::from_utf8_lossy(&names).lines().any(|l| l == case.database), "{}: {names:?} {err}", case.name);
        assert!(!String::from_utf8_lossy(&names).contains('#'));
        let (ok, backup, err) = sh(engine.dump(), vec![]).await;
        assert!(ok && backup.len() > 60, "{}: {err}", case.name);
        let (ok, _, err) = sh(engine.check(), backup.clone()).await;
        assert!(ok, "{}: {err}", case.name);

        assert!(sh(case.change.into(), vec![]).await.0);
        let changed = state().await;
        assert_ne!(first, changed, "{}", case.name);
        // Half a backup is refused and changes nothing.
        let half = backup[..backup.len() / 2].to_vec();
        assert!(!sh(engine.check(), half.clone()).await.0, "{}", case.name);
        if engine.all_or_nothing {
            assert!(!sh(engine.restore(), half).await.0, "{}", case.name);
        }
        assert_eq!(state().await, changed, "{}", case.name);

        let (ok, _, err) = sh(engine.restore(), backup).await;
        assert!(ok, "{}: {err}", case.name);
        assert_eq!(state().await, first, "{}", case.name);
        assert_eq!(folder().await, clean, "{}: nothing stays in the container", case.name);
        println!("{}: ok\n{first}", case.name);
        docker(&["rm", "-fv", &container], b"").await;
    }

    const REDIS_FILL: &str = r#"export REDISCLI_AUTH="$SECRET"; c=$(command -v redis-cli || command -v valkey-cli); [ "$($c ping)" = PONG ] && $c -n 0 set a 1 && $c -n 3 rpush l x 'y z' && $c set gone 1 ex 100000"#;
    const REDIS_CHANGE: &str = r#"export REDISCLI_AUTH="$SECRET"; c=$(command -v redis-cli || command -v valkey-cli); $c set a 2; $c -n 3 del l; $c set added 1"#;
    const REDIS_STATE: &str = r#"export REDISCLI_AUTH="$SECRET"; c=$(command -v redis-cli || command -v valkey-cli); $c get a; $c -n 3 lrange l 0 -1; $c exists added gone; $c info replication | grep role; $c config get masterauth"#;
    const SQLITE_PY: &str = "python3 -c \"import sqlite3; c = sqlite3.connect('/data/shop.db')\nfor q in '''Q'''.split(';'): print(c.execute(q).fetchall())\nc.commit()\"";

    /// Needs Docker on this computer.
    #[tokio::test]
    #[ignore]
    async fn live_41_every_engine_goes_back_to_its_backup() {
        let py = |sql: &str| -> &'static str { Box::leak(SQLITE_PY.replace('Q', sql).into_boxed_str()) };
        let mongo = |js: &str| -> &'static str {
            Box::leak(format!(r#"mongosh --quiet -u root -p "$MONGO_INITDB_ROOT_PASSWORD" --authenticationDatabase admin shop --eval '{js}'"#).into_boxed_str())
        };
        let redis = |name, run| Case { name, kind: Kind::Redis, run, database: "redis", fill: REDIS_FILL, change: REDIS_CHANGE, state: REDIS_STATE };
        futures::future::join_all([
            round_trip(Case {
                name: "postgres",
                kind: Kind::Postgres,
                run: &["-e", "POSTGRES_PASSWORD=x", "-e", "POSTGRES_DB=shop", "postgres:17-alpine"],
                database: "shop",
                fill: "psql -h 127.0.0.1 -U postgres shop -v ON_ERROR_STOP=1 -c \"CREATE TABLE t (s text); INSERT INTO t SELECT 'row ' || i FROM generate_series(1, 20000) i\"",
                change: "psql -U postgres shop -c 'DELETE FROM t; CREATE TABLE added (n int)'",
                state: "psql -U postgres shop -At -c \"SELECT count(*), max(s), to_regclass('added') FROM t\"",
            }),
            round_trip(Case {
                name: "maria",
                kind: Kind::Mysql,
                run: &["-e", "MARIADB_ROOT_PASSWORD=a'b", "-e", "MARIADB_DATABASE=shop", "mariadb:11"],
                database: "shop",
                fill: "mariadb -h 127.0.0.1 -u root \"-p$MARIADB_ROOT_PASSWORD\" shop -e \"CREATE TABLE t (n int); INSERT INTO t VALUES (1), (2)\"",
                change: "mariadb -u root \"-p$MARIADB_ROOT_PASSWORD\" shop -e 'DELETE FROM t; CREATE TABLE added (n int)'",
                state: "mariadb -u root \"-p$MARIADB_ROOT_PASSWORD\" shop -e 'SHOW TABLES; SELECT * FROM t'",
            }),
            round_trip(Case {
                name: "mongo",
                kind: Kind::Mongo,
                run: &["-e", "MONGO_INITDB_ROOT_USERNAME=root", "-e", "MONGO_INITDB_ROOT_PASSWORD=a'b: #x", "mongo:8"],
                database: "shop",
                fill: mongo("db.t.insertMany([{ n: 1 }, { n: 2 }]); db.t.createIndex({ n: 1 }, { unique: true })"),
                change: mongo("db.t.deleteOne({ n: 1 }); db.added.insertOne({}); db.t.dropIndexes()"),
                state: mongo("print(db.getCollectionNames().sort(), db.t.find({}, { _id: 0 }).sort({ n: 1 }).toArray(), db.t.getIndexes().length)"),
            }),
            round_trip(redis("redis", &["-e", "SECRET=s3cret", "redis:8", "sh", "-c", "redis-server --requirepass $SECRET --appendonly yes --masterauth other"])),
            round_trip(redis("valkey", &["-e", "SECRET=s3cret", "valkey/valkey:8", "sh", "-c", "exec valkey-server --requirepass $SECRET"])),
            round_trip(Case {
                name: "sqlite",
                kind: Kind::Sqlite,
                run: &["-v", "/data", "python:3.13-alpine", "sleep", "600"],
                database: "data.shop.db",
                fill: py("PRAGMA journal_mode=WAL; CREATE TABLE t (n int); INSERT INTO t VALUES (1), (2)"),
                change: py("DELETE FROM t; CREATE TABLE added (n int)"),
                state: py("SELECT * FROM t; SELECT name FROM sqlite_master"),
            }),
        ])
        .await;
    }
}
