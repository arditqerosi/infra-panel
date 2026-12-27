use super::*;

fn listed(files: &[&str]) -> Vec<Backup> {
    let lines: String = files.iter().map(|f| format!("5 ./db/shop/{f}\n")).collect();
    service::parse_list(&format!("/x\n{lines}"))
}

#[test]
fn a_copy_and_its_backup_are_one_row() {
    let (a, b, c) = ("20261226T030000000Z-schedule.dump", "20261225T030000000Z-schedule.dump", "20261224T030000000Z-manual.dump");
    let all = merge(listed(&[a, b]), listed(&[b, c]));
    let rows: Vec<_> = all.iter().map(|r| (r.file.as_str(), r.on_server, r.copied)).collect();
    assert_eq!(rows, vec![(a, true, false), (b, true, true), (c, false, true)]);
}

#[test]
fn only_old_scheduled_copies_are_thinned_out() {
    let mut files: Vec<String> = (1..=31).map(|day| format!("202612{day:02}T030000000Z-schedule.dump")).collect();
    files.extend((1..=31).map(|day| format!("202611{:02}T030000000Z-manual.dump", day.min(30))));
    let copies = listed(&files.iter().map(String::as_str).collect::<Vec<_>>());
    let old: Vec<_> = too_many(&copies, "schedule", KEEP_COPIES).iter().map(|b| b.file.clone()).collect();
    assert_eq!(old, vec!["20261201T030000000Z-schedule.dump"]);
}

#[test]
fn local_copies_are_found_and_half_made_ones_are_not() {
    let root = std::env::temp_dir().join(format!("copies-{}", uuid::Uuid::new_v4()));
    let folder = root.join("db/shop");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("20261226T030000000Z-schedule.dump"), "12345").unwrap();
    std::fs::write(folder.join("20261227T030000000Z-schedule.dump.part"), "1").unwrap();
    let found = service::parse_list(&local_files(&root));
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].service.as_str(), found[0].bytes), ("db", 5));
    std::fs::remove_dir_all(root).unwrap();
}
