//! Docker Compose projects on a server, and their deploys.

use super::*;

/// Needs a server with Docker, Compose, git and SFTP: PANEL_TEST_DOCKER_SSH_PORT, _KEY and _USER.
#[tokio::test]
#[ignore]
async fn live_30_works_with_a_compose_server() {
    use crate::deployment::{auto, service as deploy};
    use crate::project::model::Project;
    use crate::runtime::compose::{deploy_script, discover, ComposeRuntime};
    use crate::server::{files, service};
    use std::collections::BTreeMap;

    let var = |name: &str| std::env::var(format!("PANEL_TEST_DOCKER_SSH_{name}"));
    let (Ok(port), Ok(key), Ok(user)) = (var("PORT"), var("KEY"), var("USER")) else {
        println!("PANEL_TEST_DOCKER_SSH_* not set: skipped");
        return;
    };
    let pool = pool().await;
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES ('live-docker', 'docker', '127.0.0.1', ?, ?, 'key', ?, '')")
        .bind(port.parse::<i32>().unwrap())
        .bind(user)
        .bind(std::fs::read(key).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let server = service::find(&pool, "live-docker").await.unwrap();
    let conn = service::ssh_connect(&server).await.unwrap();

    // A repository with two commits, cloned the way a deployed project is.
    let setup = conn
        .execute_full(
            r#"set -e; rm -rf ~/origin ~/shop; git init -q -b main ~/origin; cd ~/origin
git config user.email t@example.com; git config user.name t
cat > compose.yml <<'YAML'
services:
  web:
    image: busybox:1.37
    init: true
    command: ["sh", "-c", "echo version one; sleep 3600"]
    environment: { SECRET: "${SECRET-unset}", PLAIN: "${PLAIN-unset}" }
YAML
git add .; git commit -qm one; sed -i 's/version one/version two/' compose.yml; git commit -qam two
git clone -q ~/origin ~/shop; cd ~/shop; git reset -q --hard HEAD~1; echo PLAIN=from-dotenv > .env; pwd"#,
        )
        .await
        .unwrap();
    assert_eq!(setup.status, 0, "{}", setup.stderr);
    let project = Project {
        id: "p".into(),
        server_id: server.id.clone(),
        name: "shop".into(),
        repo_url: Some("origin".into()),
        branch: "main".into(),
        deploy_path: setup.stdout.trim().to_string(),
        compose_file: "compose.yml".into(),
        pre_deploy: None,
        post_deploy: None,
        auto_deploy: true,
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

    // Auto-deploy sees the commit that is not deployed yet, then nothing more.
    let check = || async { auto::new_commit(&conn.execute(&auto::check_command(&project)).await.unwrap()) };
    let newest = check().await.expect("a new commit");
    let first = conn.execute("cd ~/shop && git rev-parse HEAD").await.unwrap().trim().to_string();

    let secret = "it's \"$HOME\" \\ a$b\ntwo";
    let variables = BTreeMap::from([("SECRET".to_string(), secret.to_string())]);
    let deployed = |commit: Option<String>| {
        let (conn, project, variables) = (&conn, &project, &variables);
        async move {
            assert!(deploy::write_variables(conn, project, variables).await.unwrap());
            conn.execute_streaming(&deploy_script(project, commit.as_deref(), true), &[], |_| {}).await.unwrap();
            conn.execute("cd ~/shop && docker compose logs web --no-log-prefix").await.unwrap()
        }
    };
    assert!(deployed(None).await.contains("version two"));
    assert_eq!(check().await, None);
    let seen = conn
        .execute_full("cd ~/shop && docker compose exec -T web printenv PLAIN SECRET; stat -c %a .env.panel")
        .await
        .unwrap();
    assert_eq!(seen.stdout, format!("from-dotenv\n{secret}\n600\n"));

    // Rollback goes to the first commit's code.
    assert!(deployed(Some(first.clone())).await.contains("version one"));
    assert_eq!(conn.execute("cd ~/shop && git rev-parse HEAD").await.unwrap().trim(), first);
    assert_ne!(first, newest);

    // The containers panel.
    let runtime = ComposeRuntime { server: service::find(&pool, "live-docker").await.unwrap() };
    let snapshot = runtime.workloads().await.unwrap();
    let web = snapshot.workloads.iter().find(|w| w.id == "ComposeService/shop/web").expect("the web service");
    assert_eq!((web.status.as_str(), web.ready), ("healthy", 1));
    let metrics = runtime.metrics().await.unwrap();
    assert!(metrics.nodes[0].mem_capacity.unwrap() > 0 && metrics.nodes[0].disk_capacity.unwrap() > 0);
    assert_eq!(metrics.instances[0].workload_id.as_deref(), Some("ComposeService/shop/web"));
    runtime.scale(&web.id, 2).await.unwrap();
    assert_eq!(runtime.workloads().await.unwrap().workloads[0].ready, 2);
    runtime.restart(&web.id).await.unwrap();
    assert!(discover(&conn).await.unwrap().iter().any(|p| p.deploy_path == project.deploy_path));

    // Logs and a shell.
    let collector = Arc::new(Collector::default());
    let instance = runtime.workloads().await.unwrap().workloads[0].instances[0].name.clone();
    let cancel = CancellationToken::new();
    let target = LogTarget { instance: instance.clone(), namespace: None, container: None, tail: Some(5), previous: false };
    let logs = runtime.logs(target, collector.clone(), "log".into(), cancel.clone());
    let _ = tokio::time::timeout(Duration::from_secs(3), logs).await;
    cancel.cancel();
    assert!(collector.named("log").iter().any(|b| b["lines"].to_string().contains("version one")));
    let target = ShellTarget { instance, namespace: None, container: None, cols: 80, rows: 24 };
    let shell = runtime.shell(target, collector.clone(), "c".into()).await.unwrap();
    shell.input.send(ShellInput::Data(b"echo in-$((40+2))\n".to_vec())).await.unwrap();
    until("the container's shell", || async { shell_output(&collector, "c").contains("in-42") }).await;
    shell.cancel.cancel();

    // Files.
    let session = service::ssh_session(&server).await.unwrap();
    let sftp = session.open_sftp().await.unwrap();
    let folder = files::list(&sftp, "shop").await.unwrap();
    assert_eq!(folder.path, project.deploy_path);
    assert!(folder.entries[0].is_dir && folder.entries.iter().any(|e| e.name == "compose.yml" && e.size > 0));
    let env_file = format!("{}/.env", folder.path);
    conn.execute(&format!("chmod 640 {env_file}")).await.unwrap();
    assert_eq!(files::read_text(&sftp, &env_file).await.unwrap(), "PLAIN=from-dotenv\n");
    files::write(&sftp, &env_file, "SHORT=ü\n".as_bytes()).await.unwrap();
    assert_eq!(files::read_text(&sftp, &env_file).await.unwrap(), "SHORT=ü\n");
    assert_eq!(conn.execute(&format!("stat -c %a {env_file}")).await.unwrap().trim(), "640");
    assert!(files::list(&sftp, "/root/nothing").await.is_err());

    // Without variables the file goes away again.
    assert!(!deploy::write_variables(&conn, &project, &BTreeMap::new()).await.unwrap());
    assert!(!folder.entries.is_empty() && files::read_text(&sftp, &format!("{}/.env.panel", folder.path)).await.is_err());
    conn.execute("cd ~/shop && docker compose down -t 1").await.unwrap();
}

/// Same server as `live_30`. A bad commit must never take the site down.
#[tokio::test]
#[ignore]
async fn live_34_a_failed_deploy_leaves_the_old_version_running() {
    use crate::deployment::{preview, service as deploy};
    use crate::project::model::Project;
    use crate::server::service;
    use std::collections::BTreeMap;

    let pool = pool().await;
    let Some(server) = docker_server(&pool).await else { return };
    let conn = service::ssh_connect(&server).await.unwrap();
    let sh = |command: &str| {
        let (conn, command) = (&conn, command.to_string());
        async move {
            let output = conn.execute_full(&command).await.unwrap();
            assert_eq!(output.status, 0, "{command}\n{}\n{}", output.stdout, output.stderr);
            output.stdout.trim().to_string()
        }
    };
    sh(r#"set -e; cd; [ ! -d roll ] || (cd roll && docker compose down -t 1 -v); rm -rf roll roll-origin
git init -q -b main roll-origin; cd roll-origin
printf 'FROM alpine:3.20\nCOPY run.sh /run.sh\nCMD ["sh", "/run.sh"]\n' > Dockerfile
printf 'echo version one; trap exit TERM; while :; do sleep 1; done\n' > run.sh
printf 'services:\n  web:\n    build: .\n    init: true\n    restart: always\n    environment: { MODE: "${MODE:-none}" }\n' > compose.yml
git add -A; git commit -qm 'version one'; cd; git clone -q roll-origin roll"#).await;
    let project = Project {
        id: "p".into(),
        server_id: server.id.clone(),
        name: "roll".into(),
        repo_url: Some("origin".into()),
        branch: "main".into(),
        deploy_path: sh("cd ~/roll && pwd").await,
        compose_file: "compose.yml".into(),
        pre_deploy: None,
        post_deploy: None,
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
    let deploy = |mode: &'static str| {
        let (conn, project) = (&conn, &project);
        async move {
            crate::deployment::rollout::keep_variables(conn, project).await.unwrap();
            deploy::write_variables(conn, project, &BTreeMap::from([("MODE".to_string(), mode.to_string())])).await.unwrap();
            let (mut deployed, mut log) = (None, Vec::new());
            let result = deploy::roll_out(conn, project, None, true, &mut deployed, &mut |line| log.push(line)).await;
            println!("--- {mode}: {result:?}\n{}", log.join("\n"));
            (result, deployed, log.join("\n"))
        }
    };
    let state = || sh("cd ~/roll && docker compose ps -q web && docker compose logs --no-log-prefix web && docker compose exec -T web printenv MODE && git log -1 --format=%s");
    let commit = |change: &str, name: &str| sh(&format!("cd ~/roll-origin && {change} && git add -A && git commit -qm '{name}'"));

    let (result, first, _) = deploy("good").await;
    result.unwrap();
    let running = state().await;
    assert!(running.ends_with("version one\ngood\nversion one"), "{running}");

    // The build fails: the running container is the very same one.
    commit("cp Dockerfile keep && echo 'RUN false' >> Dockerfile", "broken build").await;
    let seen = preview::preview(&conn, &project).await.unwrap();
    assert_eq!(seen.commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), vec!["broken build"]);
    assert_eq!(seen.files.len(), 2);
    let (result, _, _) = deploy("bad").await;
    assert!(result.unwrap_err().contains("were not touched"));
    assert_eq!(state().await, running);

    // It builds but does not stay up: back to the old image, code and variables.
    commit("mv keep Dockerfile && echo 'echo it broke; exit 3' > run.sh", "crashes").await;
    let (result, deployed, log) = deploy("bad").await;
    assert!(result.unwrap_err().ends_with("The old version runs again."));
    assert_ne!(deployed, first);
    assert!(log.contains("it broke"));
    assert!(state().await.ends_with("version one\ngood\nversion one"));

    // Unhealthy counts as well.
    commit(r#"printf 'echo sick; while :; do sleep 1; done\n' > run.sh && printf 'HEALTHCHECK --interval=1s --retries=2 CMD false\n' >> Dockerfile"#, "sick").await;
    let (result, _, _) = deploy("bad").await;
    assert!(result.unwrap_err().contains("web is unhealthy"));
    assert!(state().await.ends_with("version one\ngood\nversion one"));

    // The next good one goes out, and an edit on the server is told before it is lost.
    commit(r#"sed -i /HEALTH/d Dockerfile && printf 'echo version two; trap exit TERM; while :; do sleep 1; done\n' > run.sh"#, "version two").await;
    sh("echo '# edited' >> ~/roll/run.sh").await;
    assert_eq!(preview::preview(&conn, &project).await.unwrap().overwritten, vec!["run.sh"]);
    deploy("new").await.0.unwrap();
    assert!(state().await.ends_with("version two\nnew\nversion two"));
    assert_eq!(sh("cd ~/roll && ls .env.panel.before 2>/dev/null || echo gone").await, "gone");
    sh("cd ~/roll && docker compose down -t 1").await;
}
