use super::*;

fn project() -> Cluster {
    Cluster { id: "p".into(), namespaces: Some("shop, shop-jobs".into()), part_of: Some("live".into()), ..crate::live_tests::cluster() }
}

fn api() -> ApiAddress {
    ApiAddress { url: "https://10.0.0.1:6443".into(), authority: vec![vec![7; 100]], tls_server_name: None, unchecked: false }
}

#[test]
fn the_file_is_a_kubeconfig_that_checks_the_cluster() {
    let text = kubeconfig(&api(), &project(), "fake-token").unwrap();
    let file = kube::config::Kubeconfig::from_yaml(&text).unwrap();
    assert_eq!(file.current_context.as_deref(), Some("deploy"));
    assert_eq!(file.contexts[0].context.as_ref().unwrap().namespace.as_deref(), Some("shop"));
    let cluster = file.clusters[0].cluster.as_ref().unwrap();
    assert_eq!(cluster.server.as_deref(), Some("https://10.0.0.1:6443"));
    let pem = String::from_utf8(STANDARD.decode(cluster.certificate_authority_data.as_ref().unwrap()).unwrap()).unwrap();
    assert!(pem.starts_with("-----BEGIN CERTIFICATE-----\n") && pem.lines().all(|line| line.len() <= 64), "{pem}");
    assert_eq!(cluster.insecure_skip_tls_verify, None);
}

#[test]
fn a_project_without_a_namespace_gets_no_key() {
    assert!(kubeconfig(&api(), &Cluster { namespaces: None, ..project() }, "fake").is_err());
}

#[cfg(unix)]
#[test]
fn only_this_user_reads_the_file_also_when_it_was_there() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!("panel-key-{}", uuid::Uuid::new_v4()));
    std::fs::write(&path, "older and longer text").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    write_private(&path, "new").unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!((mode, text.as_str()), (0o600, "new"));
}

/// The limited account may only hand out the role that its own file describes.
#[test]
fn the_rights_file_has_the_same_role() {
    use serde::Deserialize;
    let file = include_str!("../../../../../deploy/panel-rbac.yaml");
    let ours = serde_norway::Deserializer::from_str(file)
        .map(|part| serde_json::Value::deserialize(part).unwrap())
        .find(|part| part["metadata"]["name"] == ROLE)
        .expect("the role is in the file");
    assert_eq!(ours["rules"], role()["rules"]);
}
