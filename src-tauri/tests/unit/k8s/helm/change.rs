use super::*;
use serde_json::json;

fn package(states: &[&str], updated: Option<String>) -> Installed {
    let versions: Vec<_> = states
        .iter()
        .enumerate()
        .map(|(index, state)| (String::new(), HelmRelease { name: "web".into(), revision: (states.len() - index) as i64, state: state.to_string(), updated: updated.clone(), ..Default::default() }))
        .collect();
    Installed { release: versions[0].1.clone(), versions, record: Record::default() }
}

#[test]
fn only_a_whole_package_is_changed() {
    let can = |states: &[&str]| can_change(Some(&package(states, None)));
    assert!(can_change(None).is_ok() && can(&["deployed"]).is_ok() && can(&["failed", "superseded"]).is_ok());
    assert!(can(&["pending-upgrade", "superseded"]).unwrap_err().contains("Go back"));
    for broken in [&["failed"][..], &["pending-install"], &["uninstalling", "superseded"]] {
        assert!(can(broken).unwrap_err().contains("Remove it first"), "{broken:?}");
    }
}

#[test]
fn helm_is_not_disturbed_while_it_works() {
    let ago = |minutes| Some((chrono::Utc::now() - chrono::Duration::minutes(minutes)).to_rfc3339());
    let open = |minutes| can_go_back(&package(&["pending-upgrade", "deployed"], ago(minutes)), &package(&["deployed"], None).release);
    assert!(open(3).unwrap_err().contains("may still be working"));
    // The target has the number of the older version.
    assert!(open(31).is_ok());
    assert!(waits_for_helm(&package(&["deployed"], ago(0)).release).is_ok());
}

#[test]
fn goes_back_only_to_what_worked() {
    let before = package(&["deployed", "failed", "superseded"], None);
    let back = |index: usize| can_go_back(&before, &before.versions[index].1);
    assert!(back(2).is_ok() && back(1).unwrap_err().contains("did not work") && back(0).unwrap_err().contains("newest"));
}

#[test]
fn a_note_fits_and_holds_no_password() {
    assert_eq!(note("  two\n lines "), ["--description", "two lines"]);
    assert!(note(" ").is_empty());
    assert!(note(&"ü".repeat(300))[1].len() <= MAX_NOTE);
    assert!(check_note("password=s3cret").is_err() && check_note("Two copies now").is_ok());
}

#[test]
fn names_are_checked() {
    assert!(valid_name("cert-manager", 53) && valid_name("a1", 53));
    for wrong in ["", "-a", "a-", "A", "a b", "a;b", "--help", "a.b"] {
        assert!(!valid_name(wrong, 53), "{wrong}");
    }
    assert!(!valid_name(&"a".repeat(54), 53));
}

#[test]
fn says_which_volumes_go() {
    let claim = |name: &str, disk: &str| serde_json::from_value::<PersistentVolumeClaim>(json!({ "metadata": { "name": name }, "spec": { "volumeName": disk }, "status": { "capacity": { "storage": "5Gi" } } })).unwrap();
    let disk = |name: &str, policy: &str| serde_json::from_value::<PersistentVolume>(json!({ "metadata": { "name": name }, "spec": { "persistentVolumeReclaimPolicy": policy } })).unwrap();
    let own = |name: &str| json!({ "kind": "PersistentVolumeClaim", "metadata": { "name": name } });
    let set = |name: &str, policy: &str| json!({ "kind": "StatefulSet", "metadata": { "name": name }, "spec": { "persistentVolumeClaimRetentionPolicy": { "whenDeleted": policy }, "volumeClaimTemplates": [{ "metadata": { "name": "data" } }] } });
    let claims = [claim("files", "d1"), claim("safe", "d2"), claim("asked", "d1"), claim("data-db-0", "d1"), claim("data-tmp-0", "d1"), claim("data-db-other", "d1")];
    let found = volumes(&claims, &[disk("d1", "Delete"), disk("d2", "Retain")], &[own("files"), own("safe"), set("db", "Retain"), set("tmp", "Delete")], &[own("asked")]);
    let found: Vec<_> = found.iter().map(|one| (one.name.as_str(), one.deleted)).collect();
    assert_eq!(found, [("files", true), ("safe", false), ("asked", false), ("data-db-0", false), ("data-tmp-0", true)]);
}

#[test]
fn volumes_of_an_operator_are_not_forgotten() {
    let claim = |name: &str, kind: &str, owner: &str| serde_json::from_value::<PersistentVolumeClaim>(json!({ "metadata": { "name": name, "ownerReferences": [{ "apiVersion": "x/v1", "kind": kind, "name": owner, "uid": "1" }] } })).unwrap();
    let claims = [claim("db-1", "Cluster", "db"), claim("else-1", "Cluster", "else")];
    let goes = [json!({ "kind": "Cluster", "metadata": { "name": "db" } })];
    let found = volumes(&claims, &[], &goes, &[]);
    assert!(found.len() == 1 && found[0].name == "db-1" && found[0].deleted);
    assert_eq!(other_volumes(&claims, &goes, &[]), ["else-1"]);
}

#[test]
fn hooks_are_named_with_their_time() {
    let hook = |name: &str, events: &[&str]| Hook { name: name.into(), kind: "Job".into(), events: Some(events.iter().map(|one| one.to_string()).collect()), ..Default::default() };
    let rendered = Rendered { manifest: String::new(), hooks: Some(vec![hook("migrate", &["pre-install", "pre-upgrade"]), hook("check", &["test"])]) };
    assert_eq!(hook_titles(&rendered.hooks_of("upgrade")), ["Job migrate (pre-install, pre-upgrade)"]);
    assert!(rendered.hooks_of("delete").is_empty());
}
