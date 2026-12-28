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
