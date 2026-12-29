use super::*;

#[test]
fn domains() {
    assert_eq!(read_domain(" Staging.Example.com. ").unwrap(), "staging.example.com");
    for wrong in ["", "localhost", "10.8.0.1", "https://a.example.com", "a.example.com/x", "a..com", "-a.com", "a b.com", "a.com;reboot", "*.example.com", "'a'.com"] {
        assert!(read_domain(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn paths() {
    let read = |list: &[&str]| read_paths(&list.iter().map(|path| path.to_string()).collect::<Vec<_>>());
    assert_eq!(read(&["/health", " /health ", "/", "", "/api?x=1"]).unwrap(), ["/health", "/api?x=1"]);
    assert!(read(&["health"]).is_err() && read(&["/a b"]).is_err() && read(&["/a#b"]).is_err());
}

pub fn domain() -> Domain {
    Domain {
        id: "v1".into(),
        gateway_id: "7d1c".into(),
        project_id: None,
        domain: "staging.example.com".into(),
        in_cluster: None,
        paths: vec!["/health".into()],
        found_paths: vec![],
        ports: vec![3000],
        unsure: vec![],
        fine_ports: vec![],
        addresses: vec!["2001:db8::24".into()],
        looked: false,
        state: None,
        was_private: false,
        doubt: None,
        told: false,
        why: None,
        result: None,
        tested_at: None,
        dns_before: None,
        created_at: String::new(),
    }
}
