//! Installs updates, restarts and rebuilds for real, so only on throwaway containers whose SSH is
//! on this computer. They are ignored by default, and skip themselves without:
//!
//! - PANEL_TEST_UPKEEP_KEY: a private key for root on all of them
//! - PANEL_TEST_UPKEEP_SYSTEMD_PORT: an old Debian with systemd, Docker, needrestart, dpkg-dev, and
//!   the users `ops` (sudo without a password) and `nobodyadmin` (no sudo). It comes back after
//!   `systemctl reboot`, and writes a new id to /var/lib/test-boot-id at each start: the kernel's
//!   own boot id does not change in a container
//! - PANEL_TEST_UPKEEP_UBUNTU_PORT: an Ubuntu without systemd, with perl and dpkg-dev, and
//!   /var/cache/apt/archives as a file system of 200 MB
//! - PANEL_TEST_UPKEEP_DOCKER_PORT: `docker:dind` with git

use crate::project::model::Project;
use crate::server::install_updates::{self as updates, End, WAIT_FOR_LOCK};
use crate::server::model::Server;
use crate::server::restart::{self, Machine};
use crate::server::service;
use crate::ssh::SshSession;
use std::time::Duration;

fn server(port: &str, user: &str) -> Option<Server> {
    let (Ok(key), Ok(port)) = (std::env::var("PANEL_TEST_UPKEEP_KEY"), std::env::var(format!("PANEL_TEST_UPKEEP_{port}_PORT"))) else {
        println!("PANEL_TEST_UPKEEP_* not set: skipped");
        return None;
    };
    Some(Server {
        id: format!("upkeep-{port}-{user}"),
        name: "throwaway".into(),
        host: "127.0.0.1".into(),
        port: port.parse().unwrap(),
        username: user.into(),
        auth_type: "key".into(),
        ssh_key_encrypted: Some(std::fs::read(key).unwrap()),
        password_encrypted: None,
        monitored: false,
        jump_server_id: None,
        created_at: String::new(),
    })
}

async fn connect(server: &Server) -> SshSession {
    service::ssh_session_long_lived(server).await.unwrap()
}

async fn sh(server: &Server, script: &str) -> String {
    let output = connect(server).await.execute_full(script).await.unwrap();
    assert_eq!(output.status, 0, "{script}\n{}\n{}", output.stdout, output.stderr);
    output.stdout.trim().to_string()
}

/// `mk <name> <version> <control lines> <postinst>` puts a package in a repository of its own on
/// the server; `index` makes apt see it.
const REPOSITORY: &str = r#"export DEBIAN_FRONTEND=noninteractive; set -e; rm -rf /repo; mkdir -p /repo; cd /repo
echo 'deb [trusted=yes] file:/repo ./' > /etc/apt/sources.list.d/panel.list
mk() { d=$(mktemp -d); mkdir -p $d/DEBIAN $d/etc; chmod 755 $d
  printf 'Package: %s\nVersion: %s\nArchitecture: all\nMaintainer: Test <test@example.com>\nDescription: test\n%b' "$1" "$2" "$3" > $d/DEBIAN/control
  echo "from $2" > $d/etc/$1.conf; echo /etc/$1.conf > $d/DEBIAN/conffiles
  printf '#!/bin/sh\n%b\n' "$4" > $d/DEBIAN/postinst; chmod 755 $d/DEBIAN/postinst
  dpkg-deb --root-owner-group -b $d /repo/$1_$2_all.deb > /dev/null; rm -rf $d; }
index() { cd /repo; dpkg-scanpackages -m . > Packages 2>/dev/null; }
"#;

async fn run(server: &Server, id: &str, wait: u32) -> (Result<String, String>, String) {
    updates::start(&connect(server).await, server, id, wait).await.unwrap();
    end(server, id).await
}

async fn end(server: &Server, id: &str) -> (Result<String, String>, String) {
    let mut log = String::new();
    let end = updates::follow(server, id, |text, _| {
        if !text.is_empty() {
            log = text.to_string();
        }
    })
    .await;
    match end {
        End::Finished(result) => (result, log),
        End::OutOfSight(why) => panic!("{why}"),
    }
}

/// Every waiting update of an old Debian, over a connection that is lost at once.
#[tokio::test]
#[ignore]
async fn live_70_installs_updates_that_outlive_the_connection() {
    let (Some(root), Some(ops), Some(stranger)) = (server("SYSTEMD", "root"), server("SYSTEMD", "ops"), server("SYSTEMD", "nobodyadmin")) else { return };
    let denied = updates::plan(&connect(&stranger).await, &stranger).await.unwrap_err();
    assert!(denied.contains("The user nobodyadmin may not use sudo"), "{denied}");

    sh(&root, &format!(
        "{REPOSITORY}dpkg --purge panel-conf panel-new panel-held panel-keep >/dev/null 2>&1
mk panel-conf 1 '' ''; mk panel-keep 1 '' ''; mk panel-held 1 '' ''; index; apt-get -qq update; apt-get -qq -y --allow-downgrades install panel-conf=1 panel-keep=1 panel-held=1
echo mine > /etc/panel-conf.conf
mk panel-new 1 '' ''; mk panel-conf 2 'Depends: panel-new\\n' 'sleep 15; umask > /etc/panel-umask'; mk panel-held 2 'Conflicts: panel-keep\\n' ''; index"
    )).await;

    let plan = updates::plan(&connect(&ops).await, &ops).await.unwrap();
    println!("{} packages, held back {:?}, warning {:?}, no space {:?}", plan.packages.len(), plan.held_back, plan.warning, plan.no_space);
    let of = |name: &str| plan.packages.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}"));
    assert_eq!((of("panel-conf").from.as_deref(), of("panel-conf").to.as_str()), (Some("1"), "2"));
    assert_eq!(of("panel-new").from, None);
    assert!(plan.held_back.contains(&"panel-held".to_string()));
    assert_eq!((plan.waits_for, plan.no_space, plan.half_installed.len()), (None, None, 0));

    let id = "it's $(touch /tmp/oops) one";
    let session = connect(&ops).await;
    updates::start(&session, &ops, id, WAIT_FOR_LOCK).await.unwrap();
    assert!(updates::start(&session, &ops, "two", 0).await.unwrap_err().contains("already being installed"));
    drop(session);
    // In a scope of its own, not in the sign-in session.
    let place = sh(&root, "cat /proc/$(cat /var/lib/deployment-app/updates/pid)/cgroup").await;
    assert!(place.contains("system.slice") && place.ends_with(".scope"), "{place}");
    // And every connection of the user is cut.
    sh(&root, "pkill -KILL -u ops; systemctl restart ssh; systemctl daemon-reexec").await;

    let (result, log) = end(&ops, id).await;
    println!("{result:?}\n{log}");
    assert_eq!(result.unwrap(), "The updates are installed. Held back: panel-held.");
    assert_eq!(sh(&root, "cat /etc/panel-conf.conf /etc/panel-umask; ls /tmp/oops 2>/dev/null; dpkg-query -W -f '${Package} ${Version}\\n' panel-conf panel-held panel-keep panel-new").await,
        "mine\n0022\npanel-conf 2\npanel-held 1\npanel-keep 1\npanel-new 1");
    assert!(updates::plan(&connect(&ops).await, &ops).await.unwrap().packages.is_empty());
}

/// What can go wrong, each with its own message.
#[tokio::test]
#[ignore]
async fn live_71_says_why_updates_were_not_installed() {
    let Some(root) = server("UBUNTU", "root") else { return };
    sh(&root, &format!("{REPOSITORY}dpkg --purge panel-a >/dev/null 2>&1
mk panel-a 1 '' ''; index; apt-get -qq update; apt-get -qq -y --allow-downgrades install panel-a=1; mk panel-a 2 '' '[ -e /etc/panel-ok ] || {{ echo no luck; exit 1; }}'; index; apt-get -qq update; rm -f /etc/panel-ok")).await;

    // Another program holds the lock.
    let hold = |seconds: u32| format!("setsid perl -e 'use Fcntl; open F, \">>/var/lib/dpkg/lock-frontend\"; $l = pack(\"s s l! l! i x4\", F_WRLCK, 0, 0, 0, 0); fcntl(F, F_SETLK, $l) or die; sleep {seconds}' >/dev/null 2>&1 </dev/null & sleep 1");
    sh(&root, &hold(12)).await;
    assert_eq!(updates::plan(&connect(&root).await, &root).await.unwrap().waits_for.as_deref(), Some("perl"));
    let blocked = restart::plan(&connect(&root).await, &root, &Machine::default()).await.unwrap();
    assert!(blocked.refused.unwrap().contains("installed on this server by perl"));
    let (result, log) = run(&root, "locked", 0).await;
    assert!(result.unwrap_err().contains("Another program was installing") && log.contains("perl still installs"), "{log}");

    // Too little space, seen before anything is installed.
    sh(&root, "dd if=/dev/zero of=/var/cache/apt/archives/fill bs=1M count=170 status=none").await;
    let plan = updates::plan(&connect(&root).await, &root).await.unwrap();
    assert!(plan.no_space.as_deref().unwrap_or_default().contains("/var/cache/apt/archives has"), "{plan:?}");
    // The lock is still held for some seconds: this run waits for it.
    let (result, log) = run(&root, "space", 6).await;
    assert!(result.unwrap_err().contains("too little free space"), "{log}");
    sh(&root, "rm /var/cache/apt/archives/fill").await;

    // A package that cannot be set up, and the way out.
    let (result, log) = run(&root, "half", 6).await;
    assert!(result.unwrap_err().contains("stopped halfway") && log.contains("no luck"), "{log}");
    assert_eq!(updates::plan(&connect(&root).await, &root).await.unwrap().half_installed, ["panel-a"]);
    sh(&root, "touch /etc/panel-ok").await;
    let (result, log) = run(&root, "again", 6).await;
    assert_eq!(result.unwrap(), "The updates are installed.");
    assert!(log.contains("Finishing it first"));

    // Killed with the server.
    sh(&root, &format!("{REPOSITORY}mk panel-a 3 '' 'sleep 30'; index; apt-get -qq update")).await;
    updates::start(&connect(&root).await, &root, "cut", 6).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(updates::look(&connect(&root).await, &root).await.unwrap().unwrap().result, None);
    sh(&root, "kill -9 $(cat /var/lib/deployment-app/updates/pid); pkill -9 apt-get; pkill -9 dpkg; true").await;
    assert!(end(&root, "cut").await.0.unwrap_err().contains("cut off"));
    assert_eq!(run(&root, "last", 6).await.0.unwrap(), "The updates are installed.");

    if let Some(alpine) = server("DOCKER", "root") {
        let other = updates::plan(&connect(&alpine).await, &alpine).await.unwrap_err();
        assert!(other.contains("Debian and Ubuntu only") && other.contains("It uses apk."), "{other}");
    }
}

/// A real `systemctl reboot` in the container. Only the boot id is put in.
#[tokio::test]
#[ignore]
async fn live_72_restarts_and_sees_which_containers_run_again() {
    let (Some(ops), Some(stranger)) = (server("SYSTEMD", "ops"), server("SYSTEMD", "nobodyadmin")) else { return };
    sh(&ops, "sudo docker rm -f $(sudo docker ps -aq) >/dev/null 2>&1; for p in no on-failure always unless-stopped; do sudo docker run -d --init --name panel-$p --restart $p busybox:1.37 sleep 9999; done; sudo docker run -d --init --name panel-stopped --restart always busybox:1.37 sleep 9999; sudo docker stop -t 1 panel-stopped").await;
    assert!(restart::plan(&connect(&stranger).await, &stranger, &Machine::default()).await.is_err());

    let machine = || Machine { boot_id: "/var/lib/test-boot-id".into(), look_every: Duration::from_secs(2), containers_within: Duration::from_secs(40), ..Machine::default() };
    let session = connect(&ops).await;
    let plan = restart::plan(&session, &ops, &machine()).await.unwrap();
    println!("{plan:#?}");
    let docker = plan.docker.as_ref().unwrap();
    let of = |back: bool| docker.running.iter().filter(|c| c.comes_back == back).map(|c| c.name.as_str()).collect::<Vec<_>>();
    assert_eq!((of(true), of(false)), (vec!["panel-always", "panel-unless-stopped"], vec!["panel-no", "panel-on-failure"]));
    assert_eq!((docker.starts.as_slice(), docker.at_boot), (["panel-stopped".to_string()].as_slice(), crate::server::upkeep::AtBoot::Yes));

    let found = restart::restart(session, &ops, &plan, &machine(), |step| println!("{step}")).await.unwrap();
    println!("{found:#?}");
    assert!(["panel-always", "panel-unless-stopped"].iter().all(|name| found.back.contains(&name.to_string())));
    assert!(found.missing.iter().any(|m| m.name == "panel-no" && m.why.contains("policy is no")));

    // The kernel of a container never restarts: without a new boot id it is not believed.
    let machine = Machine { restart: "true".into(), look_every: Duration::from_secs(1), give_up: Duration::from_secs(6), ..Machine::default() };
    let session = connect(&ops).await;
    let plan = restart::plan(&session, &ops, &machine).await.unwrap();
    let error = restart::restart(session, &ops, &plan, &machine, |_| {}).await.unwrap_err();
    assert!(error.contains("did not restart"), "{error}");
    let machine = Machine { restart: "echo 'Operation inhibited' >&2; exit 1".into(), ..machine };
    let error = restart::restart(connect(&ops).await, &ops, &plan, &machine, |_| {}).await.unwrap_err();
    assert_eq!(error, "The server refused to restart: Operation inhibited");
}

/// A fix in a base image arrives with a rebuild, and not with a deploy.
#[tokio::test]
#[ignore]
async fn live_73_a_rebuild_brings_fresh_base_images() {
    use crate::deployment::{rebuild, rollout, service as deploy};

    let Some(server) = server("DOCKER", "root") else { return };
    sh(&server, "docker rm -f panel-registry >/dev/null 2>&1; docker rmi old localhost:5000/base >/dev/null 2>&1; docker run -d --name panel-registry -p 127.0.0.1:5000:5000 registry:2 && sleep 2 && rm -rf /srv/shop && mkdir -p /srv/shop").await;
    let base = |text: &'static str| {
        let server = &server;
        async move {
            // Pushed from elsewhere: the server's own copy stays the old one.
            sh(server, &format!("docker rmi old >/dev/null 2>&1; docker tag localhost:5000/base old 2>/dev/null
printf 'FROM busybox:1.37\\nRUN echo {text} > /base\\n' | docker build -q -t localhost:5000/base - && docker push -q localhost:5000/base && {{ ! docker image inspect old >/dev/null 2>&1 || docker tag old localhost:5000/base; }}")).await
        }
    };
    base("vulnerable").await;
    sh(&server, r#"cd /srv/shop && printf 'FROM localhost:5000/base\nCOPY run.sh /\nCMD ["sh", "/run.sh"]\n' > Dockerfile && echo 'cat /base; exec sleep 9999' > run.sh
printf 'services:\n  web:\n    build: .\n    init: true\n    restart: always\n  cache:\n    image: busybox:1.37\n    init: true\n    command: sleep 9999\n' > compose.yml"#).await;
    let project = Project {
        id: "p".into(),
        server_id: server.id.clone(),
        name: "shop".into(),
        repo_url: None,
        branch: "main".into(),
        deploy_path: "/srv/shop".into(),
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
    let conn = service::ssh_connect(&server).await.unwrap();
    let go = |fresh: bool| {
        let (conn, project) = (&conn, &project);
        async move {
            rollout::keep_variables(conn, project).await.unwrap();
            let (mut deployed, mut log) = (None, Vec::new());
            let mut say = |line| log.push(line);
            let result = if fresh {
                rebuild::roll_out(conn, project, None, false, &mut deployed, &mut say).await
            } else {
                deploy::roll_out(conn, project, None, false, &mut deployed, &mut say).await
            };
            println!("--- fresh {fresh}: {result:?}\n{}", log.join("\n"));
            result
        }
    };
    let runs = || sh(&server, "cd /srv/shop && docker compose exec -T web cat /base");
    go(false).await.unwrap();
    base("fixed").await;
    go(false).await.unwrap();
    assert_eq!(runs().await, "vulnerable");
    go(true).await.unwrap();
    assert_eq!(runs().await, "fixed");

    // The new base does not work with this app: the old one comes back.
    sh(&server, "echo 'grep -q fixed /base || exit 3; exec sleep 9999' > /srv/shop/run.sh").await;
    go(false).await.unwrap();
    base("different").await;
    assert!(go(true).await.unwrap_err().ends_with("The old version runs again."));
    assert_eq!(runs().await, "fixed");
    assert_eq!(sh(&server, "docker images -q deployment-before").await, "");
    sh(&server, "cd /srv/shop && docker compose down -t 1; docker rm -f panel-registry").await;
}
