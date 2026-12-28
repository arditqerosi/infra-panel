use super::lines::{changes, cluster, install, name_for, new_secret, problems, Old};
use super::source::{read, Source};

const TOLD: &str = "server\t160016\tshop\tshop\t52428800\tpg_stat_statements\ndatabase\textra\treader\tUTF8\tc\ten_US.utf8\ten_US.utf8\t\ndatabase\tpostgres\tshop\tUTF8\tc\ten_US.utf8\ten_US.utf8\t\ndatabase\tshop\tshop\tUTF8\tc\ten_US.utf8\ten_US.utf8\t\nextension\tplpgsql\ntables\textra\t0\nextension\tplpgsql\nextension\tpg_trgm\ntables\tpostgres\t0\ntables\tshop\t1\n";

fn old(source: &Source) -> Old<'_> {
    Old { namespace: "shop", workload: "db", source, host: Some(("db", 5432)), password: Some(("db-login", "password")), size: Some(100 << 20), class: Some("local-path") }
}

#[test]
fn the_lines_bring_everything_along() {
    let source = read(TOLD).unwrap();
    let values: serde_json::Value = serde_norway::from_str(&cluster(&old(&source))).unwrap();
    let (spec, initdb) = (&values["spec"], &values["spec"]["bootstrap"]["initdb"]);
    assert_eq!(values["metadata"]["name"], "db-copies");
    assert_eq!(spec["imageName"], "ghcr.io/cloudnative-pg/postgresql:16-standard-trixie");
    assert_eq!(spec["postgresql"]["synchronous"]["number"], 1);
    assert_eq!((&initdb["database"], &initdb["owner"], &initdb["localeCollate"]), (&"shop".into(), &"shop".into(), &"en_US.utf8".into()), "the first user is not read in, and sorting would change");
    assert_eq!(spec["externalClusters"][0]["connectionParameters"], serde_json::json!({ "host": "db", "port": "5432", "user": "shop", "dbname": "postgres" }));
    assert_eq!(spec["storage"], serde_json::json!({ "size": "1Gi", "storageClass": "local-path" }));
    assert!(spec.get("enableSuperuserAccess").is_none() && problems(&old(&source)).is_empty());
    assert_eq!(new_secret(&source, "db-copies"), "db-copies-app");
    assert!(changes(&source)[0].contains("no administrator"));
}

#[test]
fn the_user_postgres_is_there_already() {
    let source = Source { first_user: "postgres".into(), user: "postgres".into(), ..read(TOLD).unwrap() };
    let values: serde_json::Value = serde_norway::from_str(&cluster(&old(&source))).unwrap();
    assert_eq!(values["spec"]["enableSuperuserAccess"], true);
    assert!(values["spec"]["bootstrap"]["initdb"].get("owner").is_none());
    assert_eq!(new_secret(&source, "db-copies"), "db-copies-superuser");
    assert!(changes(&source).is_empty());
}

#[test]
fn what_stands_in_the_way_is_told() {
    let mut source = read(&format!("{}extension\tpg_cron\n", TOLD.replace("tables\tpostgres\t0", "tables\tpostgres\t3"))).unwrap();
    source.libraries.push("pg_cron".into());
    let missing = Old { host: None, password: None, ..old(&source) };
    let told = problems(&missing).join("\n");
    for part in ["called \"postgres\"", "does not have pg_cron.", "No service", "password"] {
        assert!(told.contains(part), "{part}: {told}");
    }
    let lines = cluster(&missing);
    assert!(lines.contains("THE-SERVICE") && lines.contains("shared_preload_libraries: [\"pg_stat_statements\", \"pg_cron\"]"));
    serde_norway::from_str::<serde_json::Value>(&lines).unwrap();

    let ancient = Source { major: 13, bytes: 5 << 30, ..read(TOLD).unwrap() };
    assert!(cluster(&old(&ancient)).contains("postgresql:15-") && cluster(&old(&ancient)).contains("size: 15Gi"));
    assert!(changes(&ancient)[0].contains("becomes 15"));
    assert!(problems(&old(&Source { major: 20, ..ancient })).iter().any(|p| p.contains("newer")));
}

#[test]
fn a_locale_of_icu_stays() {
    let source = read(&TOLD.replace("shop\tshop\tUTF8\tc\ten_US.utf8\ten_US.utf8\t", "shop\tshop\tUTF8\ti\tC\tC\tde-DE")).unwrap();
    let lines = cluster(&old(&source));
    assert!(lines.contains("localeProvider: icu") && lines.contains("icuLocale: \"de-DE\""));
}

#[test]
fn half_an_answer_is_none() {
    assert!(read("").is_err() && read(&format!("{TOLD}unreadable\n")).is_err());
}

#[test]
fn names_fit_what_the_operator_takes() {
    assert_eq!(name_for(&"a".repeat(60)).len(), 50);
    assert_eq!(name_for(&format!("{}-b", "a".repeat(42))), format!("{}-copies", "a".repeat(42)));
    assert!(install().contains("release-1.31/releases/cnpg-1.31.0.yaml") && install().contains("--replicas=2"));
}
