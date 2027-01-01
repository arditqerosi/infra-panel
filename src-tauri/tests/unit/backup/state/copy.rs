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

/// Made with age 0.11.3 and an invented key: an update must not make the copies useless.
#[test]
fn a_copy_of_an_older_version_still_opens() {
    use base64::Engine;
    let key: Identity = "AGE-SECRET-KEY-1F8XS7QVS2LNUUCQETRYF33F5VM5WAN0A7C8XW0S2K89ZLQSCTS6S0NQ0H6".parse().unwrap();
    let file = base64::engine::general_purpose::STANDARD
        .decode(concat!(
            "YWdlLWVuY3J5cHRpb24ub3JnL3YxCi0+IFgyNTUxOSBQTkYxMEJFNmlCS01YNXROSGJOQTlMbDJ0SW80dkROTVNKaEhTQVpWQ3pN",
            "CjIvaDJrK3RPelFrL0FTYW1qSUF0QUNkREZreHJscUdGR3dUNUFjUlNYN2cKLT4gIlBUb11lWC1ncmVhc2UgVCItR1kzJD4gZHEv",
            "VTJvbiwgNWcKcXZXK09YN3UrVWE0bzNaWEJ6bldtTFRqcklyRkFzQjIyajBwZW5zdlJsbmxnY3ZBU2lsTzFUNURTOElBYTFuLwp4",
            "R2w3YTA3LzRDaVk4TWg0Q2RxdG0wNVNBaVZxeHozNDhnZWxUM1pmamlFNXBpOAotLS0gVmFPeGxzVDZMVWpXRmNUL0w0QUU2enU2",
            "dU1LSDlmMlZMakZkdW05SGdMSQqfxR9CZUuPvoiJsTaMJnWhoZazKxIXiOKbKti/ZudIweiA29j0i17eQkengjDf22G9njFopTsf",
            "RXkqZLgkWUWXn6F0qbKHecWOxVydM0ax4O81dWQ9RJqmT3jyZhGA1kUgnh7nBaxLt+XUymLmxLU6bb5T5ApPulYefzFvgA==",
        ))
        .unwrap();
    let (about, state) = unseal(&file, &key).unwrap();
    assert_eq!((about.token.as_str(), about.nodes[0].address.as_str(), state.as_slice()), ("invented", "10.0.0.1", b"the state".as_slice()));
}
