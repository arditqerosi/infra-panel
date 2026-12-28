use super::*;
use crate::cluster::setup::check;
use crate::cluster::setup::network::Kind;
use std::sync::Arc;

#[test]
fn tells_the_newest_problem_of_each_server() {
    let events = "a: old\nb: no space left\na: failed to pull image\n";
    assert_eq!(last_problems(events), "a: failed to pull image\nb: no space left");
    assert_eq!(last_problems(&format!("a: {}", "ü".repeat(500))).chars().count(), 303);
    assert_eq!(last_problems(""), "");
}

#[test]
fn the_first_server_stands_alone_only_when_no_other_one_ever_was_ready() {
    let node = |role, started, was_ready| SetupNode { server_id: String::new(), name: String::new(), role, address: String::new(), state: NodeState::Failed, detail: String::new(), started, was_ready, member: false };
    let first = || node(Role::Control, true, true);
    assert_eq!(only_half_joined(&[first(), node(Role::Control, true, false), node(Role::Control, false, false)]), [1]);
    assert!(only_half_joined(&[first(), node(Role::Control, true, true), node(Role::Control, true, false)]).is_empty());
    assert!(only_half_joined(&[first(), node(Role::Control, false, false), node(Role::Worker, true, false)]).is_empty());
}

/// SETUP_DB keeps the state between runs, so that a run can be killed and gone on with.
/// SETUP_SERVERS: name=host[@address],… ; the first SETUP_CONTROLS are control servers.
/// SETUP_ACTION: check, create, go-on or back; add or remove (SETUP_ADD), then add-go-on or add-back.
#[tokio::test]
#[ignore = "needs throwaway machines: SETUP_KEY, SETUP_SERVERS, SETUP_DB, SETUP_ACTION, SETUP_TOKEN"]
async fn live_53_creates_a_cluster_on_throwaway_machines() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    if env("SETUP_SERVERS").is_empty() {
        return println!("skipped: SETUP_SERVERS is not set");
    }
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(env("SETUP_DB")).create_if_missing(true);
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    service::init(pool.clone());
    let key = service::encode_ssh_key(&std::fs::read_to_string(env("SETUP_KEY")).unwrap(), None).unwrap();
    let controls: usize = env("SETUP_CONTROLS").parse().unwrap_or(3);
    let mut chosen = Vec::new();
    let mut given = Vec::new();
    for (i, entry) in env("SETUP_SERVERS").split(',').enumerate() {
        let (name, place) = entry.split_once('=').unwrap();
        let (host, address) = place.split_once('@').unwrap_or((place, place));
        given.push(address.to_string());
        sqlx::query("INSERT OR IGNORE INTO servers (id, name, host, port, username, auth_type, ssh_key_encrypted, created_at) VALUES (?1, ?1, ?2, 22, ?3, 'key', ?4, '')")
            .bind(name)
            .bind(host)
            .bind(env("SETUP_USER"))
            .bind(&key)
            .execute(&pool)
            .await
            .unwrap();
        chosen.push((service::find(&pool, name).await.unwrap(), if i < controls { Role::Control } else { Role::Worker }));
    }
    let action = env("SETUP_ACTION");
    if action == "check" || (action == "create" && env("SETUP_SKIP_CHECK").is_empty()) {
        let checked = check::check(chosen.clone()).await;
        for server in &checked.servers {
            for finding in &server.findings {
                println!("CHECK {} {:?} {} {:?}", server.name, finding.level, finding.title, finding.items);
            }
        }
        println!("CHECK ready={} network={:?}", checked.ready, checked.network);
        assert!(checked.ready);
        if action == "check" {
            return;
        }
    }
    let setup = if action == "create" {
        let nodes = chosen.iter().zip(&given).map(|((server, role), address)| SetupNode {
            server_id: server.id.clone(),
            name: server.name.clone(),
            role: *role,
            address: address.clone(),
            state: NodeState::Waiting,
            detail: String::new(),
            started: false,
            was_ready: false,
            member: false,
        });
        let network = if env("SETUP_NETWORK") == "public" { Kind::Public } else { Kind::Private };
        let setup = ClusterSetup {
            id: "live-53".into(),
            name: "live".into(),
            environment: "local".into(),
            network,
            status: Status::Running,
            message: None,
            doing: String::new(),
            log: String::new(),
            created_at: String::new(),
            adds_to: None,
            leaving: false,
            lost_claims: String::new(),
            gone: false,
            nodes: nodes.collect(),
        };
        repository::save(&pool, &setup).await.unwrap();
        setup
    } else if action == "add" {
        // SETUP_ADD: name:role,… of servers that SETUP_SERVERS lists too.
        let cluster = repository::find(&pool, "live-53").await.unwrap().unwrap();
        let mut nodes = cluster.nodes.clone();
        nodes.iter_mut().for_each(|node| node.member = true);
        for entry in env("SETUP_ADD").split(',') {
            let (name, role) = entry.split_once(':').unwrap();
            let place = chosen.iter().position(|(server, _)| server.id == name).unwrap();
            let role = if role == "control" { Role::Control } else { Role::Worker };
            nodes.push(SetupNode { server_id: name.into(), name: name.into(), role, address: given[place].clone(), state: NodeState::Waiting, detail: String::new(), started: false, was_ready: false, member: false });
        }
        let new: Vec<check::ChosenServer> = nodes.iter().filter(|n| !n.member).map(|n| check::ChosenServer { server_id: n.server_id.clone(), role: n.role }).collect();
        let checked = check::check_addition(&pool, &cluster, &new).await.unwrap();
        for server in &checked.servers {
            let found: Vec<_> = server.findings.iter().map(|f| format!("{:?} {} {:?}", f.level, f.title, f.items)).collect();
            println!("CHECK {} {:?} {found:?}", server.name, server.address);
        }
        println!("CHECK ready={} network={:?} {:?}", checked.ready, checked.network, checked.findings.iter().map(|f| &f.title).collect::<Vec<_>>());
        if !env("SETUP_ONLY_CHECK").is_empty() {
            return;
        }
        assert!(checked.ready || !env("SETUP_SKIP_CHECK").is_empty());
        let setup = ClusterSetup { id: "live-add".into(), adds_to: Some("live-53".into()), log: String::new(), nodes, ..cluster };
        repository::save(&pool, &setup).await.unwrap();
        setup
    } else {
        if action == "remove" {
            let cluster = repository::find(&pool, "live-53").await.unwrap().unwrap();
            let connection = connections::connect_once(&pool, clusters::find(&pool, "live-53").await.unwrap()).await.unwrap();
            if !env("SETUP_DEPLOY").is_empty() {
                let to = cluster.nodes.iter().find(|node| node.name == env("SETUP_DEPLOY")).unwrap();
                let deploys = Cluster { repo_path: Some("~/shop".to_string()), ..connection.cluster.clone() };
                for finding in crate::cluster::access::ready_to_deploy(&pool, &deploys, &to.server_id).await.unwrap() {
                    println!("DEPLOY {}", serde_json::to_string(&finding).unwrap());
                }
                return;
            }
            if !env("SETUP_WAY").is_empty() {
                let started = std::time::Instant::now();
                let (mut was, mut lost) = (String::new(), None);
                while started.elapsed() < Duration::from_secs(env("SETUP_WAY").parse().unwrap()) {
                    let answer = tokio::time::timeout(Duration::from_secs(5), connection.client.apiserver_version()).await;
                    let ok = matches!(answer, Ok(Ok(_)));
                    let (now, first) = connection.through().unwrap();
                    if ok && now.name != was {
                        println!("WAY through {} (first choice {}) at {} s, silent for {:?}", now.name, first.name, started.elapsed().as_secs(), lost.map(|at: std::time::Instant| at.elapsed().as_secs()));
                        was = now.name.clone();
                    }
                    lost = if ok { None } else { lost.or(Some(std::time::Instant::now())) };
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                println!("WAY end, answers: {}", lost.is_none());
                return;
            }
            if !env("SETUP_OUTAGE").is_empty() {
                let (inputs, errors) = crate::runtime::kube::KubeRuntime { client: connection.client.clone(), namespaces: None }.inputs().await;
                let folder = std::path::PathBuf::from(env("SETUP_DB")).with_extension("backups");
                let report = crate::k8s::outage::look(&pool, &connection, &inputs, errors, &folder).await.unwrap();
                println!("REPORT {}", serde_json::to_string(&report).unwrap());
                return;
            }
            for node in crate::k8s::nodes::list(&connection.client).await.unwrap() {
                let (_, plan) = crate::cluster::setup::commands::removal(&connection, &cluster, &node.name).await.unwrap();
                println!("PLAN {}", serde_json::to_string(&plan).unwrap());
            }
            if !env("SETUP_ONLY_CHECK").is_empty() {
                return;
            }
            let mut nodes = cluster.nodes.clone();
            nodes.iter_mut().for_each(|node| node.member = node.name != env("SETUP_ADD"));
            nodes.sort_by_key(|node| (node.role == Role::Worker, !node.member));
            let mut setup = ClusterSetup { id: "live-add".into(), adds_to: Some("live-53".into()), leaving: true, gone: !env("SETUP_GONE").is_empty(), log: String::new(), nodes, ..cluster };
            if !env("SETUP_START_EMPTY").is_empty() {
                let node = env("SETUP_START_EMPTY");
                let claims: Vec<String> = crate::k8s::volumes::only_on(&connection.client, &node).await.unwrap().into_iter().map(|v| v.claim).collect();
                let folder = std::path::PathBuf::from(env("SETUP_DB")).with_extension("backups");
                for made in crate::backup::cluster::dump_volumes(&connection.client, &folder, &connection.cluster, &claims).await.unwrap() {
                    println!("BACKUP {made:?}");
                }
                setup.lost_claims = serde_json::to_string(&crate::k8s::volumes::lost_claims(&connection.client, &node).await.unwrap()).unwrap();
            }
            repository::save(&pool, &setup).await.unwrap();
        }
        let id = if action == "remove" || action.starts_with("add-") { "live-add" } else { "live-53" };
        repository::find(&pool, id).await.unwrap().unwrap()
    };
    let shown = Arc::new(std::sync::Mutex::new(setup.log.len()));
    let tell = Box::new(move |setup: &ClusterSetup| {
        let mut shown = shown.lock().unwrap();
        print!("{}", &setup.log[*shown..]);
        *shown = setup.log.len();
    });
    let installation = Installation::open(pool.clone(), setup, env("SETUP_TOKEN"), Default::default(), std::path::PathBuf::from(env("SETUP_DB")).with_extension("backups"), tell).await.unwrap();
    let started = Instant::now();
    let result = if action.ends_with("back") { installation.take_back().await } else { installation.run().await };
    println!("RESULT {} after {} s", result.as_ref().map(|_| "ok").unwrap_or_else(|e| e), started.elapsed().as_secs());
    if !action.ends_with("back") && result.is_ok() {
        assert_eq!(repository::find(&pool, "live-53").await.unwrap().unwrap().status, Status::Done);
        assert!(clusters::find(&pool, "live-53").await.is_ok());
    }
}
