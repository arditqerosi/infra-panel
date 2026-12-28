use super::*;

#[test]
fn a_server_is_in_one_installation_at_a_time() {
    let claim = Claim::new("claim-a", vec!["claim-s1".into(), "claim-s2".into()]).unwrap();
    assert!(is_busy("claim-s2") && !is_busy("claim-s3"));
    assert!(Claim::new("claim-b", vec!["claim-s2".into()]).is_err());
    assert!(Claim::new("claim-a", vec!["claim-s3".into()]).is_err());
    drop(claim);
    assert!(!is_busy("claim-s2"));
}

#[test]
fn a_token_is_long_and_new_each_time() {
    let token = new_token();
    assert!(token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(token, new_token());
}

#[tokio::test]
async fn the_preview_never_holds_a_token() {
    let servers = vec![PlannedServer { name: "a".into(), role: Role::Control, address: [10, 0, 0, 1].into() }];
    let preview = preview_cluster(servers, None).await.unwrap();
    assert!(preview.configs[0].text.contains(HIDDEN_TOKEN));
    assert!(preview.firewall.contains("10.0.0.1"));
}

#[test]
fn a_server_leaves_only_when_the_cluster_survives_it() {
    let node = |role| SetupNode { server_id: String::new(), name: "n".into(), role, address: String::new(), state: NodeState::Ready, detail: String::new(), started: true, was_ready: true, member: true };
    let (control, worker) = (node(Role::Control), node(Role::Worker));
    assert!(refusal(&control, true, 2, 2, 3).unwrap().contains("first control server"));
    assert!(refusal(&control, false, 2, 1, 3).unwrap().contains("majority"));
    assert_eq!(refusal(&control, false, 2, 2, 3), None);
    assert_eq!(refusal(&control, false, 1, 1, 1), None);
    assert!(refusal(&control, false, 1, 0, 1).is_some());
    assert!(refusal(&worker, false, 1, 1, 0).unwrap().contains("No other server"));
    assert!(weaker(&control, 2).unwrap().contains("no more than 1"));
    assert!(weaker(&control, 1).is_some());
    assert_eq!(weaker(&control, 0), None, "the only one is refused anyway");
    assert_eq!((weaker(&control, 3), weaker(&worker, 2)), (None, None));
}
