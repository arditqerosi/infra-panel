//! Backups of the databases on a server, and copies of them.

use super::*;

/// The server of `live_30`, with Postgres, MariaDB and MySQL images. Its own folder and project.
#[tokio::test]
#[ignore]
async fn live_31_backs_up_and_restores_databases() {
    use crate::backup::service::{self as backup, Busy, Kind, Reason};
    use crate::project::model::Project;
    use crate::server::monitor::tests::{look_command, read_problems};
    use crate::server::service;

    let var = |name: &str| std::env::var(format!("PANEL_TEST_DOCKER_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user)) = (var("PORT"), var("KEY"), var("USER")) else {
        println!("PANEL_TEST_DOCKER_SSH_* not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('live-db', 'db', '127.0.0.1', ?, ?, 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(user)
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let server = service::find(&pool, "live-db").await.unwrap();
    let session = service::ssh_session_long_lived(&server).await.unwrap();
    let sh = |command: String| {
        let session = &session;
        async move {
            let out = session.execute_full(&command).await.unwrap();
            assert_eq!(out.status, 0, "{command}\n{}\n{}", out.stdout, out.stderr);
            out.stdout.trim().to_string()
        }
    };
    sh(r#"rm -rf ~/dbs ~/.deployment-backups/live-p; mkdir -p ~/dbs/secrets; cd ~/dbs; echo -n "s3cr't" > secrets/pw
cat > compose.yml <<'YAML'
services:
  pg: { image: "postgres:17-alpine", environment: { POSTGRES_USER: shop, POSTGRES_PASSWORD: "${PW:?needed}" } }
  old:
    image: postgres:14-alpine
    environment: { POSTGRES_PASSWORD_FILE: /run/pw, POSTGRES_DB: legacy }
    volumes: ["./secrets/pw:/run/pw:ro"]
  maria: { image: "mariadb:11", environment: { MARIADB_ROOT_PASSWORD: "a'b $$x", MARIADB_DATABASE: app } }
  my: { image: "mysql:8.4", environment: { MYSQL_RANDOM_ROOT_PASSWORD: "1", MYSQL_USER: u, MYSQL_PASSWORD: pw, MYSQL_DATABASE: app } }
  cache: { image: "redis:8", command: "redis-server --requirepass 's3c$PW'" }
  notes: { image: "python:3.13-alpine", init: true, command: ["sleep", "3600"], volumes: ["./notes:/data"] }
  web: { image: "busybox:1.37", init: true, command: ["sleep", "3600"] }
YAML
mkdir notes; echo "PW=x" > .env.panel; docker compose --env-file .env.panel up -d --quiet-pull 2>&1"#.into()).await;
    let project = Project {
        id: "live-p".into(),
        server_id: server.id.clone(),
        name: "dbs".into(),
        repo_url: None,
        branch: "main".into(),
        deploy_path: "~/dbs".into(),
        compose_file: "compose.yml".into(),
        pre_deploy: None,
        post_deploy: None,
        auto_deploy: false,
        discovered: false,
        environment: None,
        backup_before_deploy: true,
        backup_schedule: None,
        backup_hour: 3,
        backup_copy_to: None,
        deployed_by: "app".into(),
        only_when_ci_passed: false,
        created_at: String::new(),
    };
    let pg = |sql: &str| format!("docker exec dbs-pg-1 psql -X -At -v ON_ERROR_STOP=1 -U shop -c {}", crate::ssh::shell_quote(sql));
    let old = |sql: &str| format!("docker exec dbs-old-1 psql -X -At -v ON_ERROR_STOP=1 -U postgres -d legacy -c {}", crate::ssh::shell_quote(sql));
    let maria = |sql: &str| {
        let sql = crate::ssh::shell_quote(sql);
        format!(r#"docker exec -e MYSQL_PWD="a'b \$x" dbs-maria-1 mariadb -u root -N -B app -e {sql}"#)
    };
    let my = |sql: &str| format!("docker exec -e MYSQL_PWD=pw dbs-my-1 mysql -h 127.0.0.1 -u u -N -B app -e {}", crate::ssh::shell_quote(sql));
    for command in [pg("SELECT 1"), old("SELECT 1"), maria("SELECT 1"), my("SELECT 1")] {
        until(&command, || async { session.execute_full(&command).await.unwrap().status == 0 }).await;
    }
    // The images restart once after their first start: only a server on the network is the final one.
    sh("for c in pg old; do for i in $(seq 60); do docker exec dbs-$c-1 pg_isready -q -h 127.0.0.1 && break; sleep 1; done; done; for i in $(seq 60); do docker exec -e MYSQL_PWD=\"a'b \\$x\" dbs-maria-1 mariadb -h 127.0.0.1 -u root -e 'SELECT 1' >/dev/null 2>&1 && break; sleep 1; done".into()).await;

    sh(pg("CREATE EXTENSION pg_trgm; CREATE SCHEMA \"Odd one\"; CREATE TABLE \"Odd one\".t (id int); CREATE TABLE users (id serial PRIMARY KEY, name text); INSERT INTO users (name) VALUES ('ann'), ('$HOME ''x'' \\ ü'); CREATE INDEX ON users USING gin (name gin_trgm_ops); CREATE ROLE reader; GRANT SELECT ON users TO reader; ALTER DATABASE shop SET work_mem = '7MB'; SELECT lo_from_bytea(4242, 'blob')")).await;
    sh(old("CREATE TABLE t (n int); INSERT INTO t VALUES (1)")).await;
    sh(maria("CREATE TABLE t (n int, s varchar(20) CHARACTER SET utf8mb4); INSERT INTO t VALUES (1, 'ü😀'); CREATE VIEW v AS SELECT n FROM t; CREATE TRIGGER g BEFORE INSERT ON t FOR EACH ROW SET NEW.n = NEW.n + 1; ALTER DATABASE app COLLATE utf8mb4_bin")).await;
    sh(my("CREATE TABLE t (n int); INSERT INTO t VALUES (1)")).await;

    let cache = |command: &str| format!("docker exec -e REDISCLI_AUTH=s3cx dbs-cache-1 redis-cli {command}");
    let notes = |sql: &str| format!("docker exec dbs-notes-1 python3 -c {}", crate::ssh::shell_quote(&format!("import sqlite3; c = sqlite3.connect('/data/n.db'); print(c.execute('{sql}').fetchall()); c.commit()")));
    sh(cache("set k one")).await;
    sh(notes("CREATE TABLE t AS SELECT 1 AS n")).await;
    let databases = backup::databases(&session, &project).await.unwrap();
    let mut found: Vec<_> = databases.iter().map(|d| (d.service.as_str(), d.name.as_str(), d.kind)).collect();
    found.sort_by_key(|d| d.0);
    assert_eq!(found, vec![("cache", "redis", Kind::Redis), ("maria", "app", Kind::Mysql), ("my", "app", Kind::Mysql), ("notes", "data.n.db", Kind::Sqlite), ("old", "legacy", Kind::Postgres), ("pg", "shop", Kind::Postgres)]);
    assert_eq!(backup::dump_all(&session, &project, Reason::Manual).await.unwrap().databases.len(), 6);
    let backups = backup::list(&session, &project.id).await.unwrap();
    assert_eq!(backups.len(), 6, "{backups:?}");
    assert!(backups.iter().all(|b| b.bytes > 100 && b.path.starts_with("/root/.deployment-backups/live-p/")));
    assert_eq!(sh(format!("stat -c %a {}", backups[0].path)).await, "600");
    let file = |service: &str| backups.iter().find(|b| b.service == service).unwrap().file.clone();

    // A migration that must be undone: a changed table, a new one, and a schema that is gone.
    sh(pg("ALTER TABLE users ADD COLUMN age int; DELETE FROM users WHERE id = 1; CREATE TABLE added (id int); DROP SCHEMA \"Odd one\" CASCADE; CREATE PUBLICATION p FOR TABLE users; SELECT lo_unlink(4242)")).await;
    let before = backup::restore(&session, &project, "pg", "shop", &file("pg")).await.unwrap();
    assert!(before.ends_with("-restore.dump"));
    assert_eq!(sh(pg("SELECT id || name FROM users ORDER BY id")).await, "1ann\n2$HOME 'x' \\ ü");
    let state = "SELECT to_regclass('added') IS NULL, to_regclass('\"Odd one\".t') IS NOT NULL, has_table_privilege('reader', 'users', 'SELECT'), current_setting('work_mem'), convert_from(lo_get(4242), 'UTF8'), (SELECT nspowner::regrole FROM pg_namespace WHERE nspname = 'public'), nextval('users_id_seq'), (SELECT count(*) FROM pg_publication)";
    assert_eq!(sh(pg(state)).await, "t|t|t|7MB|blob|pg_database_owner|3|0");
    // And back again, from the backup that was made on the way.
    backup::restore(&session, &project, "pg", "shop", &before).await.unwrap();
    assert_eq!(sh(pg("SELECT count(*), max(age) IS NULL, to_regclass('added') IS NOT NULL FROM users")).await, "1|t|t");

    // A damaged backup changes nothing, in either kind.
    sh("cd ~/.deployment-backups/live-p; f=$(ls pg/shop/*-manual.dump); n=$(stat -c %s $f); head -c $((n * 9 / 10)) $f > x; mv x $f; f=$(ls maria/app/*-manual.sql.gz); cp $f keep; gunzip -c keep | head -c 900 | gzip > $f".into()).await;
    let refused = backup::restore(&session, &project, "pg", "shop", &file("pg")).await.unwrap_err();
    assert!(refused.starts_with("Nothing was changed."), "{refused}");
    assert_eq!(sh(pg("SELECT count(*) FROM users")).await, "1");
    sh(maria("INSERT INTO t VALUES (5, 'later')")).await;
    let refused = backup::restore(&session, &project, "maria", "app", &file("maria")).await.unwrap_err();
    assert!(refused.starts_with("Nothing was changed.") && refused.contains("not complete"), "{refused}");
    assert_eq!(sh(maria("SELECT GROUP_CONCAT(n ORDER BY n) FROM t")).await, "1,6");
    // One that is whole but fails half way: the database goes back to what it was.
    sh("cd ~/.deployment-backups/live-p/maria/app; f=$(ls *-manual.sql.gz); { gunzip -c ../../keep | grep -v 'Dump completed'; echo 'NOT SQL;'; echo '-- Dump completed'; } | gzip > $f".into()).await;
    let refused = backup::restore(&session, &project, "maria", "app", &file("maria")).await.unwrap_err();
    assert!(refused.contains("was put back as it was"), "{refused}");
    assert_eq!(sh(maria("SELECT GROUP_CONCAT(n ORDER BY n) FROM t")).await, "1,6");
    sh("cd ~/.deployment-backups/live-p; mv keep $(ls maria/app/*-manual.sql.gz)".into()).await;

    sh(my("INSERT INTO t VALUES (2); CREATE TABLE added (n int)")).await;
    sh(old("INSERT INTO t VALUES (2); CREATE TABLE added (n int)")).await;
    sh(cache("set k two")).await;
    sh(notes("DROP TABLE t")).await;
    for (service, name) in [("maria", "app"), ("my", "app"), ("old", "legacy"), ("cache", "redis"), ("notes", "data.n.db")] {
        backup::restore(&session, &project, service, name, &file(service)).await.unwrap();
    }
    assert_eq!(sh(maria("SELECT CONCAT(n, s, @@collation_database) FROM t; SELECT * FROM v; INSERT INTO t VALUES (7, ''); SELECT max(n) FROM t")).await, "1ü😀utf8mb4_bin\n1\n8");
    assert_eq!(sh(cache("get k")).await, "one");
    assert_eq!(sh(notes("SELECT * FROM t")).await, "[(1,)]");
    assert_eq!(sh(my("SHOW TABLES; SELECT n FROM t")).await, "t\n1");
    assert_eq!(sh(old("SELECT n, to_regclass('added') IS NULL FROM t")).await, "1|t");

    // The app's own backups are thinned out, a person's are not; nothing half made stays behind.
    sh("cd ~/.deployment-backups/live-p/old/legacy; for i in $(seq 10 25); do cp *-manual.dump 202001${i}T000000000Z-deploy.dump; cp *-manual.dump 202001${i}T000000000Z-restore.dump; done".into()).await;
    backup::dump_all(&session, &project, Reason::BeforeDeploy).await.unwrap();
    // The oldest one is about to be thinned out itself: it must still be there to be restored.
    backup::restore(&session, &project, "old", "legacy", "20200110T000000000Z-restore.dump").await.unwrap();
    let kept = backup::list(&session, &project.id).await.unwrap();
    let count = |reason: &str| kept.iter().filter(|b| b.service == "old" && b.reason == reason).count();
    assert_eq!((count("deploy"), count("manual"), count("restore")), (10, 1, 10));
    assert_eq!(sh("cd ~/.deployment-backups/live-p; find . -name '*.part' -o -name '.restore*'".into()).await, "");
    backup::delete(&session, &project.id, "old", "legacy", &file("old")).await.unwrap();
    assert!(backup::restore(&session, &project, "old", "legacy", &file("old")).await.unwrap_err().contains("no longer"));
    drop(Busy::start(&project.id).unwrap());

    // The background look at the same server.
    let look = || async { read_problems(&session.execute_full(&look_command()).await.unwrap().stdout) };
    let (health, problems) = look().await;
    assert_eq!(health.containers, Some(7));
    assert!(health.host.unwrap().disk_capacity.unwrap() > 0 && !problems.contains_key("container:dbs-web-1"));
    sh("docker run -d --name crasher busybox:1.37 sh -c 'exit 3'; docker wait crasher".into()).await;
    assert_eq!(look().await.1.get("container:crasher").unwrap(), "crasher stopped (exit code 3)");

    // A saved command's exit status.
    let mut text = String::new();
    let status = session.execute_streaming_until("echo hi; echo no >&2; exit 4", |t| text.push_str(&t), CancellationToken::new()).await.unwrap();
    assert_eq!((status, text.replace('\r', "")), (Some(4), "hi\nno\n".to_string()));
    sh("docker rm crasher; cd ~/dbs && docker compose --env-file .env.panel down -v -t 1 2>&1; rm -rf ~/dbs ~/.deployment-backups/live-p".into()).await;
}

/// The server of `live_30`, and `PANEL_TEST_INNER_HOST`: a second one with the same user and key on
/// port 22, that only the first one can reach. Both with cron.
#[tokio::test]
#[ignore]
async fn live_33_goes_through_a_jump_server_and_copies_backups() {
    use crate::backup::copies::Place;
    use crate::backup::service::{self as backup};
    use crate::cron::service as cron;
    use crate::server::{files, service};

    let var = |name: &str| std::env::var(format!("PANEL_TEST_{name}"));
    let (Ok(port), Ok(key), Ok(user), Ok(inner)) = (var("DOCKER_SSH_PORT"), var("DOCKER_SSH_KEY"), var("DOCKER_SSH_USER"), var("INNER_HOST")) else {
        println!("PANEL_TEST_DOCKER_SSH_* or PANEL_TEST_INNER_HOST not set: skipped");
        return;
    };
    let pool = pool().await;
    let key = std::fs::read(key).unwrap();
    for (id, host, port, jump) in [("live-out", "127.0.0.1", port.parse::<i32>().unwrap(), None), ("live-in", inner.as_str(), 22, Some("live-out"))] {
        sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, jump_server_id, created_at) VALUES (?1, ?1, ?2, ?3, ?4, 'key', ?5, ?6, '')")
            .bind(id).bind(host).bind(port).bind(&user).bind(&key).bind(jump).execute(&pool).await.unwrap();
    }
    service::init(pool.clone());
    let outer = service::ssh_session_long_lived(&service::find(&pool, "live-out").await.unwrap()).await.unwrap();
    let behind = service::find(&pool, "live-in").await.unwrap();
    let inside = service::ssh_session_long_lived(&behind).await.unwrap();
    let name = |s: &str| s.trim().to_string();
    assert_ne!(name(&outer.execute("hostname").await.unwrap()), name(&inside.execute("hostname").await.unwrap()));

    // A terminal outlives the session it was opened from, also through a jump server.
    let mut pty = service::ssh_session_long_lived(&behind).await.unwrap().start_pty_shell(80, 24).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    pty.write(b"echo in-$((40+2))\n").await.unwrap();
    let (mut seen, mut buf) = (String::new(), [0u8; 4096]);
    for _ in 0..300 {
        let n = pty.read(&mut buf).await.unwrap();
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(seen.contains("in-42"), "{seen}");

    // Cron: only the line that is changed changes.
    let conn = service::ssh_connect(&behind).await.unwrap();
    conn.execute("crontab -r 2>/dev/null; true").await.unwrap();
    assert!(cron::list(&conn).await.unwrap().is_empty());
    let table = "# keep me\nPATH=/usr/bin:/bin\n\n0 3 * * * echo 'a  b' 50%\n@daily /srv/x one two three four five\n";
    assert_eq!(conn.execute_with_input("crontab -", table.as_bytes()).await.unwrap().status, 0);
    let jobs = cron::add(&conn, "*/5 * * * *", "/srv/ping").await.unwrap();
    assert_eq!(jobs.len(), 3);
    cron::toggle(&conn, jobs[0].id).await.unwrap();
    cron::delete(&conn, jobs[1].id).await.unwrap();
    assert_eq!(conn.execute("crontab -l").await.unwrap(), "# keep me\nPATH=/usr/bin:/bin\n\n#DISABLED# 0 3 * * * echo 'a  b' 50%\n*/5 * * * * /srv/ping\n");
    conn.execute("crontab -r").await.unwrap();

    // Files.
    inside.execute("rm -rf /tmp/live-files; mkdir -p /tmp/live-files/full; cd /tmp/live-files; echo x > full/a; ln -s full link; ln -s nowhere broken").await.unwrap();
    let sftp = inside.open_sftp().await.unwrap();
    let at = |name: &str| format!("/tmp/live-files/{name}");
    files::make_folder(&sftp, &at(""), "new").await.unwrap();
    assert!(files::make_folder(&sftp, &at(""), "new").await.unwrap_err().contains("already exists"));
    files::rename(&sftp, &at("new"), "a b").await.unwrap();
    assert!(files::rename(&sftp, &at("a b"), "full").await.unwrap_err().contains("already exists"));
    assert!(files::rename(&sftp, &at("a b"), "broken").await.is_err());
    assert!(files::remove(&sftp, &at("full")).await.unwrap_err().contains("not empty"));
    for gone in ["a b", "link", "broken"] {
        files::remove(&sftp, &at(gone)).await.unwrap();
    }
    assert_eq!(name(&inside.execute("cd /tmp/live-files; find . -type f; ls").await.unwrap()), "./full/a\nfull");

    // A command that stops reading must not leave the sender waiting.
    let mut endless = tokio::io::repeat(7);
    let stopped = tokio::time::timeout(Duration::from_secs(20), outer.execute_from("head -c 1000 >/dev/null; echo 'disk full' >&2; exit 1", &mut endless)).await;
    assert_eq!(stopped.expect("it hangs").unwrap_err().to_string(), "disk full");

    // Copies: 20 MB, so that it is more than any window or buffer on the way.
    let make = "rm -rf ~/.deployment-backups/live-c; mkdir -p ~/.deployment-backups/live-c/db/shop; cd ~/.deployment-backups/live-c/db/shop";
    outer.execute(&format!("{make}; head -c 20000000 /dev/urandom > 20261226T030000000Z-schedule.dump; echo m > 20261225T030000000Z-manual.dump; echo d > 20261224T030000000Z-deploy.dump")).await.unwrap();
    inside.execute("rm -rf ~/.deployment-backups/live-c").await.unwrap();
    let sum = "cd ~/.deployment-backups/live-c/db/shop && sha256sum *Z-schedule.dump";
    let wanted = outer.execute(sum).await.unwrap();
    let root = std::env::temp_dir().join(format!("live-copies-{}", uuid::Uuid::new_v4()));
    for place in [Place::Remote(service::ssh_session_long_lived(&behind).await.unwrap()), Place::Local(root.clone())] {
        assert_eq!(place.sync(&outer, "live-c").await.unwrap(), 2);
        assert_eq!(place.sync(&outer, "live-c").await.unwrap(), 0);
        let copies = place.list("live-c").await.unwrap();
        assert_eq!(copies.iter().map(|b| b.reason.as_str()).collect::<Vec<_>>(), vec!["schedule", "manual"]);
        // The server loses it, and gets it back from the copy.
        outer.execute("rm ~/.deployment-backups/live-c/db/shop/*-schedule.dump").await.unwrap();
        place.bring_back(&outer, "live-c", &copies[0]).await.unwrap();
        assert_eq!(outer.execute(sum).await.unwrap(), wanted);
        // A copy that is cut off is not taken for one.
        let mut wrong = copies[0].clone();
        wrong.bytes += 1;
        assert!(place.bring_back(&outer, "live-c", &wrong).await.unwrap_err().contains("not complete"));
        assert_eq!(outer.execute(sum).await.unwrap(), wanted);
        place.delete("live-c", "db", "shop", &copies[1].file).await.unwrap();
        assert_eq!(place.list("live-c").await.unwrap().len(), 1);
    }
    assert_eq!(inside.execute(sum).await.unwrap(), wanted);
    assert_eq!(name(&inside.execute("stat -c %a ~/.deployment-backups/live-c/db/shop/*").await.unwrap()), "600");
    assert_eq!(backup::list(&outer, "live-c").await.unwrap().len(), 3);
    std::fs::remove_dir_all(root).unwrap();
    for session in [&outer, &inside] {
        session.execute("rm -rf ~/.deployment-backups/live-c /tmp/live-files").await.unwrap();
    }
}
