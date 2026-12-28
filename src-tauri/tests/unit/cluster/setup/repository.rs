use super::*;

pub(crate) async fn database() -> DbPool {
    let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    crate::db::run_migrations(&pool).await.unwrap();
    pool
}

async fn add_server(pool: &DbPool, id: &str) {
    sqlx::query("INSERT INTO servers (id, name, host, port, username, auth_type, created_at) VALUES (?1, ?1, 'h', 22, 'root', 'key', '')").bind(id).execute(pool).await.unwrap();
}

fn setup() -> ClusterSetup {
    let node = |id: &str, role| SetupNode { server_id: id.into(), name: id.into(), role, address: "10.0.0.1".into(), state: NodeState::Waiting, detail: String::new(), started: false, was_ready: false };
    ClusterSetup {
        id: "c".into(),
        name: "shop".into(),
        environment: "production".into(),
        network: Kind::Public,
        status: Status::Running,
        message: None,
        doing: String::new(),
        log: String::new(),
        created_at: String::new(),
        nodes: vec![node("s2", Role::Control), node("s1", Role::Worker)],
    }
}

#[tokio::test]
async fn keeps_the_order_and_what_changed() {
    let pool = database().await;
    add_server(&pool, "s1").await;
    add_server(&pool, "s2").await;
    let mut wanted = setup();
    save(&pool, &wanted).await.unwrap();
    wanted.nodes[0].state = NodeState::Ready;
    wanted.nodes[0].was_ready = true;
    wanted.log = "x".into();
    save(&pool, &wanted).await.unwrap();
    let found = find(&pool, "c").await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(&found).unwrap(), serde_json::to_value(&wanted).unwrap());
}

#[tokio::test]
async fn a_closed_app_leaves_it_stopped_and_not_running() {
    let pool = database().await;
    add_server(&pool, "s1").await;
    add_server(&pool, "s2").await;
    save(&pool, &setup()).await.unwrap();
    migrate(&pool).await.unwrap();
    let found = &unfinished(&pool).await.unwrap()[0];
    assert_eq!(found.status, Status::Stopped);
    assert!(found.message.as_ref().unwrap().contains("app was closed"));
}

#[tokio::test]
async fn only_an_unfinished_cluster_holds_a_server() {
    let pool = database().await;
    add_server(&pool, "s1").await;
    add_server(&pool, "s2").await;
    let mut it = setup();
    save(&pool, &it).await.unwrap();
    assert_eq!(unfinished_with(&pool, "s1").await.unwrap().as_deref(), Some("shop"));
    it.status = Status::Done;
    save(&pool, &it).await.unwrap();
    assert_eq!(unfinished_with(&pool, "s1").await.unwrap(), None);
    delete(&pool, "c").await.unwrap();
    assert!(find(&pool, "c").await.unwrap().is_none());
}
