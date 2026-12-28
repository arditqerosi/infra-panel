use super::exec::ask;
use super::find::Target;
use super::transfer::{dump, dump_all, restore};
use super::*;
use crate::backup::copies::Place;
use crate::backup::engines::Kind;
use crate::backup::service::{Database, Reason};
use crate::cluster::model::Cluster;
use crate::cluster::service::connect_once;
use crate::error::map_err;
use k8s_openapi::api::core::v1::Pod;
use kube::api::ListParams;
use kube::Api;
use serde_json::json;
use std::time::Duration;

/// Reads and writes as PANEL_TEST_PANEL_KUBECONFIG, which has the rights of deploy/panel-rbac.yaml.
/// The images must be in the cluster, or it must be able to get them.
#[tokio::test]
#[ignore]
async fn live_42_backs_up_and_restores_the_databases_of_a_cluster() {
    use crate::live_tests;
    use k8s_openapi::api::apps::v1::Deployment;
    use k8s_openapi::api::core::v1::{Namespace, PersistentVolumeClaim};
    use kube::api::{DeleteParams, PostParams};
    let Ok(path) = std::env::var("PANEL_TEST_PANEL_KUBECONFIG") else { return };
    let pool = live_tests::pool().await;
    let admin = live_tests::conn().await;
    let (all, post) = (Api::<Namespace>::all(admin.client.clone()), PostParams::default());
    all.create(&post, &serde_json::from_value(json!({ "metadata": { "name": "panel-dbs" } })).unwrap()).await.unwrap();
    let volumes = Api::<PersistentVolumeClaim>::namespaced(admin.client.clone(), "panel-dbs");
    for name in ["notes", "files"] {
        volumes
            .create(&post, &serde_json::from_value(json!({ "metadata": { "name": name }, "spec": { "accessModes": ["ReadWriteOnce"], "resources": { "requests": { "storage": "10Mi" } } } })).unwrap())
            .await
            .unwrap();
    }
    let deployments = Api::<Deployment>::namespaced(admin.client.clone(), "panel-dbs");
    // See `live_46`: two images that only start for someone who agreed to their licenses.
    let licensed = std::env::var("PANEL_TEST_LICENSES").as_deref() == Ok("accepted");
    let mut servers = vec![
        ("pg", "postgres:17-alpine", json!([{ "name": "POSTGRES_PASSWORD", "value": "x" }, { "name": "POSTGRES_DB", "value": "shop" }]), json!([]), None),
        ("maria", "mariadb:11", json!([{ "name": "MARIADB_ROOT_PASSWORD", "value": "a'b" }, { "name": "MARIADB_DATABASE", "value": "shop" }]), json!([]), None),
        ("mongo", "mongo:8", json!([{ "name": "MONGO_INITDB_ROOT_USERNAME", "value": "root" }, { "name": "MONGO_INITDB_ROOT_PASSWORD", "value": "pw" }]), json!([]), None),
        ("cache", "redis:8", json!([{ "name": "SECRET", "value": "s3cret" }]), json!(["redis-server", "--requirepass", "$(SECRET)"]), None),
        ("notes", "python:3.13-alpine", json!([]), json!(["sleep", "3000"]), Some("notes")),
        ("web", "busybox:1.37", json!([]), json!(["sleep", "3000"]), None),
        ("files", "busybox:1.37", json!([]), json!(["sleep", "3000"]), Some("files")),
    ];
    if licensed {
        servers.push(("mssql", "mcr.microsoft.com/mssql/server:2022-latest", json!([{ "name": "ACCEPT_EULA", "value": "Y" }, { "name": "MSSQL_SA_PASSWORD", "value": "Pass-w0rd" }]), json!([]), None));
        servers.push(("oracle", "container-registry.oracle.com/database/free:latest", json!([]), json!([]), None));
    }
    for (name, image, env, args, mount) in servers {
        let mounts = mount.map_or(json!([]), |_| json!([{ "name": "data", "mountPath": "/data" }]));
        let claims = mount.map_or(json!([]), |claim| json!([{ "name": "data", "persistentVolumeClaim": { "claimName": claim } }]));
        let deployment = json!({ "metadata": { "name": name }, "spec": { "selector": { "matchLabels": { "app": name } }, "template": {
            "metadata": { "labels": { "app": name } },
            "spec": { "terminationGracePeriodSeconds": 1, "volumes": claims, "containers": [{ "name": "main", "image": image, "env": env, "args": args, "volumeMounts": mounts }] } } } });
        deployments.create(&post, &serde_json::from_value(deployment).unwrap()).await.unwrap();
    }
    let cluster = Cluster { id: "live-b".into(), kubeconfig_path: Some(path), context: None, namespaces: None, ..live_tests::cluster() };
    let panel = connect_once(&pool, cluster).await.unwrap();
    let client = &panel.client;
    // By hand, in the same container the app finds.
    let by_hand = |name: &'static str, script: &'static str| async move {
        let pods = Api::<Pod>::namespaced(client.clone(), "panel-dbs").list(&ListParams::default().labels(&format!("app={name}"))).await.map_err(map_err)?;
        let pod = pods.items.first().and_then(|p| p.metadata.name.clone()).ok_or("no pod")?;
        let database = Database { service: String::new(), name: String::new(), kind: Kind::Sqlite, container: "main".into() };
        ask(client, &Target { database, namespace: "panel-dbs".into(), pod, password: String::new(), claims: Vec::new() }, script).await
    };
    const PG: &str = "psql -h 127.0.0.1 -U postgres shop -At -v ON_ERROR_STOP=1 -c";
    let mut cases: Vec<(&str, &str, String, String, String)> = vec![
        ("pg", "shop", format!("{PG} \"CREATE TABLE t AS SELECT i, md5(i::text) || md5((i + 1)::text) AS s FROM generate_series(1, 400000) i\""), format!("{PG} 'DELETE FROM t WHERE i > 5; CREATE TABLE added (n int)'"), format!("{PG} \"SELECT count(*), md5(string_agg(s, '' ORDER BY i)), to_regclass('added') FROM t\"")),
        ("maria", "shop", "mariadb -h 127.0.0.1 -u root \"-pa'b\" shop -e 'CREATE TABLE t (n int); INSERT INTO t VALUES (1), (2)'".into(), "mariadb -u root \"-pa'b\" shop -e 'DROP TABLE t'".into(), "mariadb -u root \"-pa'b\" shop -N -e 'SHOW TABLES; SELECT SUM(n) FROM t' 2>&1 || true".into()),
        ("mongo", "shop", "mongosh --quiet -u root -p pw --authenticationDatabase admin shop --eval 'db.t.insertOne({ n: 1 })'".into(), "mongosh --quiet -u root -p pw --authenticationDatabase admin shop --eval 'db.t.drop(); db.added.insertOne({})'".into(), "mongosh --quiet -u root -p pw --authenticationDatabase admin shop --eval 'print(db.getCollectionNames(), db.t.countDocuments())'".into()),
        ("cache", "redis", "[ \"$(redis-cli -a s3cret set k one)\" = OK ]".into(), "redis-cli -a s3cret set k two".into(), "redis-cli -a s3cret get k".into()),
        ("notes", "data.n.db", "python3 -c \"import sqlite3; c = sqlite3.connect('/data/n.db'); c.execute('CREATE TABLE t AS SELECT 1 AS n'); c.commit()\"".into(), "python3 -c \"import sqlite3; c = sqlite3.connect('/data/n.db'); c.execute('DELETE FROM t'); c.commit()\"".into(), "python3 -c \"import sqlite3; print(sqlite3.connect('/data/n.db').execute('SELECT * FROM t').fetchall())\"".into()),
    ];
    if licensed {
        let mssql = |sql: &str| format!("/opt/mssql-tools18/bin/sqlcmd -S localhost -U sa -P Pass-w0rd -C -b -h -1 -W -Q \"SET NOCOUNT ON; {sql}\"");
        cases.push(("mssql", "shop", mssql("CREATE DATABASE shop; EXEC('SELECT TOP 100000 a.object_id AS n, NEWID() AS s INTO shop.dbo.t FROM sys.all_objects a, sys.all_objects b')"), mssql("DELETE TOP (9) FROM shop.dbo.t"), mssql("SELECT COUNT(*), CHECKSUM_AGG(CHECKSUM(*)) FROM shop.dbo.t")));
        let oracle = |sql: &str| format!("printf '%s\\n' 'WHENEVER SQLERROR EXIT FAILURE' 'SET HEADING OFF FEEDBACK OFF' \"{sql}\" | ORACLE_PDB_SID=FREEPDB1 sqlplus -s -l / as sysdba");
        cases.push(("oracle", "FREEPDB1.SHOP", oracle("CREATE USER shop IDENTIFIED BY abc QUOTA UNLIMITED ON users;\nCREATE TABLE shop.t AS SELECT level AS n, standard_hash(level) AS s FROM dual CONNECT BY level <= 50000;"), oracle("DELETE FROM shop.t WHERE n < 9;"), oracle("SELECT count(*) || ' ' || sum(ora_hash(s)) FROM shop.t;")));
    }
    let cases: &'static [_] = Box::leak(cases.into_boxed_slice());
    for (name, _, fill, ..) in cases {
        let mut last = String::new();
        for _ in 0..90 {
            match by_hand(name, fill).await {
                Ok(_) => { last.clear(); break }
                Err(e) => last = e,
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        assert!(last.is_empty(), "{name}: {last}");
    }
    let root = std::env::temp_dir().join(format!("live-cluster-{}", uuid::Uuid::new_v4()));
    let look = dump_all(client, &root, &panel.cluster, Reason::Manual, |_| true).await.unwrap();
    let names: Vec<_> = look.targets.iter().map(|t| (t.database.service.clone(), t.database.name.clone())).collect();
    let mut expected: Vec<_> = cases.iter().map(|(name, database, ..)| (format!("panel-dbs.{name}"), database.to_string())).collect();
    expected.sort();
    assert_eq!(names, expected);
    assert_eq!(look.not_covered, ["panel-dbs.files: volume files has no database that this app knows"]);
    let here = Place::Local(root.clone());
    let made = here.list("live-b").await.unwrap();
    assert_eq!(made.len(), cases.len());
    println!("{:?}", made.iter().map(|b| (&b.service, b.bytes)).collect::<Vec<_>>());

    for (name, database, _, change, state) in cases {
        let service = format!("panel-dbs.{name}");
        let backup = made.iter().find(|b| b.service == service).unwrap();
        let first = by_hand(name, state).await.unwrap();
        by_hand(name, change).await.unwrap();
        let changed = by_hand(name, state).await.unwrap();
        assert_ne!(first, changed, "{name}");
        // One that lost its end is refused.
        let whole = std::fs::read(&backup.path).unwrap();
        std::fs::write(&backup.path, &whole[..whole.len() * 9 / 10]).unwrap();
        let refused = restore(client, &root, &panel.cluster, &service, database, &backup.file).await.unwrap_err();
        assert!(refused.starts_with("Nothing was changed."), "{name}: {refused}");
        assert_eq!(by_hand(name, state).await.unwrap(), changed, "{name}");
        std::fs::write(&backup.path, &whole).unwrap();
        let before = restore(client, &root, &panel.cluster, &service, database, &backup.file).await.unwrap();
        assert_eq!(by_hand(name, state).await.unwrap(), first, "{name}");
        restore(client, &root, &panel.cluster, &service, database, &before).await.unwrap();
        assert_eq!(by_hand(name, state).await.unwrap(), changed, "{name}: back again");
    }
    let lines = before_deploy(&panel, &root).await.unwrap();
    assert_eq!(lines.len(), cases.len() + 1, "{lines:?}");
    let halves = std::process::Command::new("find").args([root.to_str().unwrap(), "-name", "*.part"]).output().unwrap();
    assert!(halves.stdout.is_empty());

    // A pod that is gone in the middle leaves no backup behind.
    let count = here.list("live-b").await.unwrap().len();
    let pg = look.targets.iter().find(|t| t.database.name == "shop" && t.database.service.ends_with("pg")).unwrap();
    let mut gone = pg.clone();
    gone.pod = "no-such-pod".into();
    assert!(dump(client, &root, "live-b", &gone, Reason::Manual).await.is_err());
    assert_eq!(here.list("live-b").await.unwrap().len(), count);
    std::fs::remove_dir_all(root).unwrap();
    all.delete("panel-dbs", &DeleteParams::default()).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn live_43_copies_backups_from_here_to_a_server_and_back() {
    use crate::live_tests;
    let pool = live_tests::pool().await;
    let Some(server) = live_tests::docker_server(&pool).await else { return };
    let root = std::env::temp_dir().join(format!("live-43-{}", uuid::Uuid::new_v4()));
    let folder = root.join("live-43/shop.pg/shop");
    std::fs::create_dir_all(&folder).unwrap();
    let data: Vec<u8> = (0..3_000_000u32).flat_map(|n| n.to_le_bytes()).collect();
    for name in ["20261226T030000000Z-schedule.dump", "20261225T030000000Z-deploy.dump"] {
        std::fs::write(folder.join(name), &data).unwrap();
    }
    let place = Place::of(&pool, &root, Some(&server.id)).await.unwrap().unwrap();
    for _ in 0..2 {
        place.sync_from_here(&root, "live-43").await.unwrap();
    }
    let copies = place.list("live-43").await.unwrap();
    assert_eq!(copies.iter().map(|b| (b.reason.as_str(), b.bytes)).collect::<Vec<_>>(), [("schedule", data.len() as u64)]);
    std::fs::remove_dir_all(&root).unwrap();
    place.bring_here(&root, "live-43", &copies[0]).await.unwrap();
    assert!(std::fs::read(folder.join(&copies[0].file)).unwrap() == data);
    place.delete("live-43", "shop.pg", "shop", &copies[0].file).await.unwrap();
    assert!(place.list("live-43").await.unwrap().is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}
