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
    for _ in 0..90 {
        filled = sh(case.fill.into(), vec![]).await;
        if filled.0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    assert!(filled.0, "{}: {} {}", case.name, String::from_utf8_lossy(&filled.1), filled.2);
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

/// The two big images only start for someone who agreed to a license: read it, then set
/// PANEL_TEST_LICENSES=accepted.
fn licenses_accepted() -> bool {
    let accepted = std::env::var("PANEL_TEST_LICENSES").as_deref() == Ok("accepted");
    if !accepted {
        println!("PANEL_TEST_LICENSES not set: skipped");
    }
    accepted
}

#[tokio::test]
#[ignore]
async fn live_46_sql_server_goes_back_to_its_backup() {
    if !licenses_accepted() {
        return;
    }
    let mssql = |sql: &str| -> &'static str {
        Box::leak(format!(r#"/opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P "$MSSQL_SA_PASSWORD" -C -b -h -1 -W -Q "SET NOCOUNT ON; {sql}""#).into_boxed_str())
    };
    round_trip(Case {
        name: "mssql",
        kind: Kind::Mssql,
        run: &["--platform", "linux/amd64", "-e", "ACCEPT_EULA=Y", "-e", "MSSQL_SA_PASSWORD=Pass'w 0rd$x", "mcr.microsoft.com/mssql/server:2022-latest"],
        database: "shop",
        fill: mssql("CREATE DATABASE shop; EXEC('USE shop; CREATE TABLE t (n int, s nvarchar(20)); INSERT INTO t VALUES (1, N''ë''), (2, N''b'')')"),
        change: mssql("USE shop; DELETE FROM t WHERE n = 1; EXEC('CREATE TABLE added (n int)')"),
        state: mssql("SELECT n, CONVERT(varbinary, s) FROM shop.dbo.t ORDER BY n; SELECT name FROM shop.sys.tables ORDER BY 1; SELECT user_access_desc FROM sys.databases WHERE name = 'shop'"),
    })
    .await;
}

#[tokio::test]
#[ignore]
async fn live_47_oracle_goes_back_to_its_backup() {
    if !licenses_accepted() {
        return;
    }
    let oracle = |sql: &str| -> &'static str {
        Box::leak(format!("printf '%s\n' 'WHENEVER SQLERROR EXIT FAILURE' 'SET HEADING OFF FEEDBACK OFF' \"{sql}\" | ORACLE_PDB_SID=FREEPDB1 sqlplus -s -l / as sysdba").into_boxed_str())
    };
    round_trip(Case {
        name: "oracle",
        kind: Kind::Oracle,
        run: &["container-registry.oracle.com/database/free:latest"],
        database: "FREEPDB1.SHOP",
        fill: oracle("CREATE USER other NO AUTHENTICATION QUOTA UNLIMITED ON users;
CREATE TABLE other.theirs (n number);
CREATE USER shop IDENTIFIED BY abc QUOTA UNLIMITED ON users;
GRANT CREATE SESSION TO shop;
GRANT SELECT ON other.theirs TO shop;
CREATE TABLE shop.t (n number PRIMARY KEY, s varchar2(20));
INSERT INTO shop.t VALUES (1, 'a');
INSERT INTO shop.t VALUES (2, 'b');
GRANT SELECT ON shop.t TO other;
CREATE VIEW shop.broken AS SELECT n FROM shop.t;"),
        change: oracle("DELETE FROM shop.t WHERE n = 1;
CREATE TABLE shop.added (n number);
DROP VIEW shop.broken;
REVOKE SELECT ON shop.t FROM other;"),
        state: oracle("SELECT n || s FROM shop.t ORDER BY 1;
SELECT object_type || ' ' || object_name FROM dba_objects WHERE owner = 'SHOP' AND object_name NOT LIKE 'SYS%' ORDER BY 1;
SELECT grantee || ' ' || table_name FROM dba_tab_privs WHERE grantee IN ('SHOP', 'OTHER') ORDER BY 1;
SELECT account_status FROM dba_users WHERE username = 'SHOP';
SELECT count(*) || ' folders' FROM dba_directories WHERE directory_name LIKE 'PANEL%';"),
    })
    .await;
}
