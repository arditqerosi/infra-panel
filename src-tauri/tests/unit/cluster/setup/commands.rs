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
    assert!(refusal(&control, 0, 0, 3).unwrap().contains("only control server"));
    assert!(refusal(&control, 2, 1, 3).unwrap().contains("majority"));
    assert_eq!(refusal(&control, 2, 2, 3), None);
    assert_eq!(refusal(&control, 1, 1, 1), None);
    assert!(refusal(&control, 1, 0, 1).is_some());
    assert!(refusal(&worker, 1, 1, 0).unwrap().contains("No other server"));
    assert!(weaker(&control, 2).unwrap().contains("no more than 1"));
    assert!(weaker(&control, 1).is_some());
    assert_eq!(weaker(&control, 0), None, "the only one is refused anyway");
    assert_eq!((weaker(&control, 3), weaker(&worker, 2)), (None, None));
}

#[test]
fn counts_the_control_servers_that_answer_without_the_dead_one() {
    let nodes: Vec<SetupNode> = [("a", Role::Control), ("b", Role::Control), ("c", Role::Control), ("w", Role::Worker)]
        .into_iter()
        .map(|(id, role)| SetupNode { server_id: id.into(), name: id.into(), role, address: id.into(), state: NodeState::Ready, detail: String::new(), started: true, was_ready: true, member: false })
        .collect();
    let cluster = change_record(
        ClusterSetup { id: "c".into(), name: "shop".into(), environment: "local".into(), network: Kind::Private, status: Status::Done, message: None, doing: String::new(), log: String::new(), created_at: String::new(), adds_to: None, leaving: false, gone: false, lost_claims: String::new(), nodes: vec![] },
        nodes,
        false,
    );
    let seen = [("n-a", "a", false), ("n-b", "b", true), ("n-c", "c", true), ("n-w", "w", true), ("other", "x", true)].map(|(name, address, ready)| ClusterNode { name: name.into(), address: address.into(), ready });
    assert_eq!(position(&cluster, &seen, "n-a").unwrap(), Some(0));
    assert_eq!(position(&cluster, &seen, "other").unwrap(), None);
    assert!(position(&cluster, &seen, "n-z").is_err());
    assert_eq!(controls_without(&cluster, &seen, 0), (2, 2));
    assert_eq!(controls_without(&cluster, &seen, 1), (2, 1));
    let change = without(cluster, 0);
    assert_eq!(change.nodes.iter().map(|n| (n.name.as_str(), n.member)).collect::<Vec<_>>(), [("b", true), ("c", true), ("a", false), ("w", true)]);
    assert!(change.leaving && !change.gone);
}
