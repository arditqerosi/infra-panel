use super::*;

#[test]
fn rewrites_the_any_address_to_loopback() {
    assert_eq!(loopback_host("0.0.0.0"), "127.0.0.1");
    assert_eq!(loopback_host("10.0.0.5"), "10.0.0.5");
    assert_eq!(loopback_host("k3s.internal"), "k3s.internal");
}

#[test]
fn keeps_scheme_and_sets_host_and_port() {
    let uri: http::Uri = "https://0.0.0.0:61054".parse().unwrap();
    assert_eq!(
        with_authority(&uri, "127.0.0.1", 61054).unwrap().to_string(),
        "https://127.0.0.1:61054/"
    );
    assert_eq!(api_port(&"https://k3s.internal".parse().unwrap()), 443);
    assert_eq!(api_port(&"https://k3s.internal:6443".parse().unwrap()), 6443);
}

#[test]
fn splits_the_namespace_list() {
    let mut cluster = sample();
    assert_eq!(cluster.namespace_list(), None);
    cluster.namespaces = Some(" platform, monitoring ,".to_string());
    assert_eq!(
        cluster.namespace_list(),
        Some(vec!["platform".to_string(), "monitoring".to_string()])
    );
}

#[test]
fn read_only_clusters_refuse_writes() {
    let mut cluster = sample();
    assert!(ensure_writable(&cluster).is_ok());
    cluster.read_only = true;
    assert!(ensure_writable(&cluster).is_err());
}

pub fn sample() -> Cluster {
    Cluster {
        id: "c1".into(),
        name: "local".into(),
        access_kind: "kubeconfig".into(),
        kubeconfig_path: None,
        context: None,
        server_id: None,
        remote_kubeconfig_path: None,
        environment: "local".into(),
        read_only: false,
        repo_path: None,
        profile_path: "infra/panel.yaml".into(),
        namespaces: None,
        monitored: false,
        more_servers: None,
        part_of: None,
        created_at: String::new(),
    }
}
