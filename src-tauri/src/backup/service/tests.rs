use super::*;

#[test]
fn only_backups_are_listed() {
    let list = parse_list(
        "/root/.deployment-backups/p\n120 ./db/shop/20261226T101530123Z-manual.dump\n7 ./db/shop/.restore.abc/all.sql\n\
             9 ./db/shop/notes.txt\n300 ./sql/app/20261227T101530123Z-deploy.sql.gz\n",
    );
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].service.as_str(), list[0].reason.as_str()), ("sql", "deploy"));
    assert_eq!(list[1].path, "/root/.deployment-backups/p/db/shop/20261226T101530123Z-manual.dump");
    assert_eq!(list[1].at, "2026-12-26T10:15:30.123+00:00");
    assert!(parse_list("").is_empty());
}

#[test]
fn a_path_cannot_leave_the_backup_folder() {
    let file = "20261226T101530123Z-manual.dump";
    assert!(backup_path("p", "db", "shop", file).is_ok());
    for (service, database, file) in [
        ("..", "shop", file),
        ("db", "a/b", file),
        ("db", "$(id)", file),
        ("db", "shop", "../../x.dump"),
        ("db", "shop", "20261226T101530123Z-manual.dump; rm x"),
        ("db", "shop", ".bashrc"),
    ] {
        assert!(backup_path("p", service, database, file).is_err(), "{service} {database} {file}");
    }
}

#[test]
fn one_thing_at_a_time_per_project() {
    let first = Busy::start("busy-test").unwrap();
    assert!(Busy::start("busy-test").is_err() && is_busy("busy-test"));
    drop(first);
    assert!(!is_busy("busy-test"));
}
