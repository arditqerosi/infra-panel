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
    let node = |id: &str, role| SetupNode { server_id: id.into(), name: id.into(), role, address: "10.0.0.1".into(), state: NodeState::Waiting, detail: String::new(), started: false, was_ready: false, member: false };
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
        adds_to: None,
        leaving: false,
        lost_claims: String::new(),
        gone: false,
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
async fn a_cluster_holds_its_servers_until_it_is_deleted() {
    let pool = database().await;
    add_server(&pool, "s1").await;
    add_server(&pool, "s2").await;
    let mut it = setup();
    save(&pool, &it).await.unwrap();
    assert_eq!(cluster_with(&pool, "s1").await.unwrap().as_deref(), Some("shop"));
    it.status = Status::Done;
    save(&pool, &it).await.unwrap();
    assert_eq!(cluster_with(&pool, "s1").await.unwrap().as_deref(), Some("shop"));
    delete(&pool, "c").await.unwrap();
    assert_eq!(cluster_with(&pool, "s1").await.unwrap(), None);
    assert!(find(&pool, "c").await.unwrap().is_none());
}

#[tokio::test]
async fn added_servers_join_the_cluster_only_at_the_end() {
    let pool = database().await;
    for id in ["s1", "s2", "s3"] {
        add_server(&pool, id).await;
    }
    let mut cluster = setup();
    cluster.status = Status::Done;
    save(&pool, &cluster).await.unwrap();
    let mut adding = ClusterSetup { id: "a".into(), adds_to: Some("c".into()), status: Status::Stopped, ..cluster.clone() };
    adding.nodes.iter_mut().for_each(|node| node.member = true);
    adding.nodes.push(SetupNode { server_id: "s3".into(), name: "s3".into(), member: false, was_ready: true, ..cluster.nodes[1].clone() });
    save(&pool, &adding).await.unwrap();
    assert_eq!(find(&pool, "a").await.unwrap().unwrap().cluster_id(), "c");
    assert_eq!(find(&pool, "c").await.unwrap().unwrap().status, Status::Done, "the cluster itself is not unfinished");
    assert_eq!(find(&pool, "c").await.unwrap().unwrap().nodes.len(), 2);

    finish_change(&pool, &adding).await.unwrap();
    let nodes = find(&pool, "c").await.unwrap().unwrap().nodes;
    assert_eq!(nodes.iter().map(|n| n.server_id.as_str()).collect::<Vec<_>>(), ["s2", "s1", "s3"]);
    assert!(nodes[2].was_ready);
    assert!(find(&pool, "a").await.unwrap().is_none());
    assert!(finish_change(&pool, &cluster).await.is_err());

    let mut leaving = ClusterSetup { id: "l".into(), adds_to: Some("c".into()), leaving: true, status: Status::Running, nodes, ..cluster };
    leaving.nodes.iter_mut().for_each(|node| node.member = node.server_id != "s1");
    let owner = crate::cluster::model::Cluster { id: "c".into(), server_id: Some("s1".into()), ..crate::live_tests::cluster() };
    crate::cluster::repository::save(&pool, &owner).await.unwrap();
    let project = crate::cluster::model::Cluster { id: "shop".into(), ..owner.clone() }.reached_like(&owner);
    crate::cluster::repository::save(&pool, &project).await.unwrap();
    save(&pool, &leaving).await.unwrap();
    assert_eq!(change_of(&pool, "c").await.unwrap().as_deref(), Some("l"));
    finish_change(&pool, &leaving).await.unwrap();
    let nodes = find(&pool, "c").await.unwrap().unwrap().nodes;
    assert_eq!(nodes.iter().map(|n| n.server_id.as_str()).collect::<Vec<_>>(), ["s2", "s3"]);
    assert_eq!(change_of(&pool, "c").await.unwrap(), None);
    for id in ["c", "shop"] {
        assert_ne!(crate::cluster::repository::find(&pool, id).await.unwrap().server_id.as_deref(), Some("s1"), "{id} goes on through a server that is there");
    }
}

#[tokio::test]
async fn a_new_control_server_replaces_all_that_were_lost() {
    let pool = database().await;
    for id in ["s1", "s2", "s3"] {
        add_server(&pool, id).await;
    }
    save(&pool, &setup()).await.unwrap();
    let owner = crate::cluster::model::Cluster { id: "c".into(), server_id: Some("s2".into()), ..crate::live_tests::cluster() };
    crate::cluster::repository::save(&pool, &owner).await.unwrap();
    crate::cluster::repository::save(&pool, &crate::cluster::model::Cluster { id: "shop".into(), ..owner.clone() }.reached_like(&owner)).await.unwrap();
    let new = SetupNode { server_id: "s3".into(), name: "s3".into(), address: "10.0.0.3".into(), ..setup().nodes.remove(0) };
    replace_controls(&pool, "c", &new).await.unwrap();
    let nodes: Vec<_> = find(&pool, "c").await.unwrap().unwrap().nodes.into_iter().map(|n| (n.server_id, n.role, n.address)).collect();
    assert_eq!(nodes, [("s3".to_string(), Role::Control, "10.0.0.3".to_string()), ("s1".to_string(), Role::Worker, "10.0.0.1".to_string())]);
    for id in ["c", "shop"] {
        assert_eq!(crate::cluster::repository::find(&pool, id).await.unwrap().server_id.as_deref(), Some("s3"), "{id}");
    }
}
