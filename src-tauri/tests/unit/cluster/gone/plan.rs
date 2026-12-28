use super::*;

fn yaml<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_norway::from_str(text).unwrap()
}

fn pod(name: &str, owner: &str, claim: &str) -> Pod {
    let owners = if owner.is_empty() { String::new() } else { format!("{{ apiVersion: v1, kind: {owner}, name: {name}, uid: x, controller: true }}") };
    let volumes = if claim.is_empty() { String::new() } else { format!("{{ name: v, persistentVolumeClaim: {{ claimName: {claim} }} }}") };
    yaml(&format!("metadata: {{ namespace: shop, name: {name}, ownerReferences: [{owners}] }}\nspec: {{ containers: [], volumes: [{volumes}] }}\nstatus: {{ phase: Running }}"))
}

#[test]
fn only_a_server_that_was_away_for_long_is_given_up() {
    let node = |status: &str| yaml::<Node>(&format!("status: {{ conditions: [{{ type: Ready, status: '{status}', lastTransitionTime: 2026-12-28T10:00:00Z }}] }}"));
    assert!(away_since(&node("True")).unwrap_err().contains("answers the cluster again"));
    let since = away_since(&node("Unknown")).unwrap();
    let at = |time: &str| Some(DateTime::parse_from_rfc3339(time).unwrap().to_utc()).unwrap();
    assert!(too_early(since, at("2026-12-28T10:04:00Z")).unwrap().contains("4 minutes"));
    assert_eq!(too_early(since, at("2026-12-28T10:05:00Z")), None);
    assert_eq!(too_early(None, at("2026-12-28T10:05:00Z")), None);
}

#[test]
fn says_what_does_not_move_by_itself() {
    let pods = [pod("db-0", "StatefulSet", ""), pod("files", "ReplicaSet", "files"), pod("shared", "ReplicaSet", "elsewhere"), pod("web", "ReplicaSet", ""), pod("agent", "DaemonSet", "files"), pod("lone", "", "files")];
    assert_eq!(stuck(&pods, &BTreeSet::from(["shop/files"])), ["shop/db-0", "shop/files"]);
}

#[test]
fn a_claim_has_the_newest_backup_of_its_app() {
    let at = |day: u32| DateTime::parse_from_rfc3339(&format!("2026-12-{day:02}T03:00:00Z")).unwrap().to_utc();
    let newest = BTreeMap::from([("shop.db".to_string(), at(1)), ("shop.db.main".to_string(), at(2)), ("shop.dbx".to_string(), at(9))]);
    let found = backups_of(&[pod("db", "StatefulSet", "data"), pod("web", "ReplicaSet", "files")], &newest);
    assert_eq!(found, BTreeMap::from([("shop/data".to_string(), at(2))]));
}
