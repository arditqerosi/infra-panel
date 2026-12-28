use super::*;

fn about() -> About {
    About { token: "join".into(), nodes: vec![CopiedNode { name: "a".into(), address: "10.0.0.1".into() }] }
}

#[test]
fn a_copy_opens_only_with_its_own_key() {
    let (key, state) = (Identity::generate(), vec![7u8; 100_000]);
    let sealed = seal(&about(), &state, &key).unwrap();
    assert!(!sealed.windows(4).any(|w| w == b"join"));
    let (read, same) = unseal(&sealed, &key).unwrap();
    assert_eq!((read.token.as_str(), read.nodes[0].name.as_str(), same), ("join", "a", state));
    assert!(unseal(&sealed, &Identity::generate()).is_err());
    assert!(unseal(&sealed[..sealed.len() - 1], &key).is_err(), "one that is cut off");
}

#[test]
fn a_key_is_made_once() {
    assert!(saved_key("once").unwrap().is_none());
    let first = key("once").unwrap().to_public().to_string();
    assert_eq!(key("once").unwrap().to_public().to_string(), first);
}

#[tokio::test]
async fn a_change_that_goes_on_has_its_copy_already() {
    let root = std::env::temp_dir().join(format!("state-{}", uuid::Uuid::new_v4()));
    let before = Utc::now().to_rfc3339();
    let at = |reason| root.join(relative(&folder_of("x"), SERVICE, NAME, &file_name(STATE, reason)).unwrap());
    assert_eq!(newest(&root, "x").await, None);
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    write(&at(Reason::Schedule), b"1").await.unwrap();
    assert!(newest(&root, "x").await.is_some());
    assert!(!has_copy_since(&root, "x", &before).await, "one on schedule is not the one for the change");
    write(&at(Reason::BeforeChange), b"2").await.unwrap();
    assert!(has_copy_since(&root, "x", &before).await);
    assert!(!has_copy_since(&root, "x", &Utc::now().to_rfc3339()).await);
    assert!(Place::Local(root.clone()).list("x").await.unwrap().is_empty(), "not among the backups of the databases");
    std::fs::remove_dir_all(root).unwrap();
}
