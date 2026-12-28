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
    let node = |role, started, was_ready| SetupNode { server_id: String::new(), name: String::new(), role, address: String::new(), state: NodeState::Failed, detail: String::new(), started, was_ready };
    let first = || node(Role::Control, true, true);
    assert_eq!(only_half_joined(&[first(), node(Role::Control, true, false), node(Role::Control, false, false)]), [1]);
    assert!(only_half_joined(&[first(), node(Role::Control, true, true), node(Role::Control, true, false)]).is_empty());
    assert!(only_half_joined(&[first(), node(Role::Control, false, false), node(Role::Worker, true, false)]).is_empty());
}

/// SETUP_DB keeps the state between runs, so that a run can be killed and gone on with.
/// SETUP_SERVERS: name=host[@address],… ; the first SETUP_CONTROLS are control servers.
/// SETUP_ACTION: check, create, go-on or back.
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
            nodes: nodes.collect(),
        };
        repository::save(&pool, &setup).await.unwrap();
        setup
    } else {
        repository::find(&pool, "live-53").await.unwrap().unwrap()
    };
    let shown = Arc::new(std::sync::Mutex::new(setup.log.len()));
    let tell = Box::new(move |setup: &ClusterSetup| {
        let mut shown = shown.lock().unwrap();
        print!("{}", &setup.log[*shown..]);
        *shown = setup.log.len();
    });
    let installation = Installation::open(pool.clone(), setup, env("SETUP_TOKEN"), Default::default(), tell).await.unwrap();
    let started = Instant::now();
    let result = if action == "back" { installation.take_back().await } else { installation.run().await };
    println!("RESULT {} after {} s", result.as_ref().map(|_| "ok").unwrap_or_else(|e| e), started.elapsed().as_secs());
    if action != "back" && result.is_ok() {
        assert_eq!(repository::find(&pool, "live-53").await.unwrap().unwrap().status, Status::Done);
        assert!(clusters::find(&pool, "live-53").await.is_ok());
    }
}
