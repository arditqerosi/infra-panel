use super::*;

const KUBECONFIG: &str = "apiVersion: v1
kind: Config
current-context: one
clusters:
  - { name: a, cluster: { server: 'https://192.0.2.1:6443' } }
  - { name: b, cluster: { server: 'https://192.0.2.2:6443' } }
contexts:
  - { name: one, context: { cluster: a, user: u } }
  - { name: two, context: { cluster: b, user: u } }
";

#[test]
fn another_connection_is_another_target() {
    let file = std::env::temp_dir().join(format!("target-{}.yaml", Uuid::new_v4()));
    std::fs::write(&file, KUBECONFIG).unwrap();
    let local = Cluster { kubeconfig_path: Some(file.to_string_lossy().to_string()), context: None, repo_path: Some("/srv/shop".into()), ..crate::live_tests::cluster() };
    let first = target(&local).unwrap();
    assert_eq!(target(&Cluster { name: "renamed".into(), context: Some("one".into()), ..local.clone() }).unwrap(), first);
    assert_ne!(target(&Cluster { context: Some("two".into()), ..local.clone() }).unwrap(), first);
    assert_ne!(target(&Cluster { repo_path: Some("/srv/other".into()), ..local.clone() }).unwrap(), first);
    // `kubectl config use-context` changes nothing in the app.
    std::fs::write(&file, KUBECONFIG.replace("current-context: one", "current-context: two")).unwrap();
    assert_ne!(target(&local).unwrap(), first);
    std::fs::remove_file(file).unwrap();

    let remote = Cluster { access_kind: ACCESS_SSH_TUNNEL.into(), server_id: Some("s1".into()), ..local };
    assert_ne!(target(&Cluster { server_id: Some("s2".into()), ..remote.clone() }).unwrap(), target(&remote).unwrap());
}

#[test]
fn only_the_same_steps_go_on() {
    let profile = |steps: &str| serde_norway::from_str::<Profile>(&format!("name: shop\npipeline: {{ steps: [{steps}] }}")).unwrap();
    let step = |id: &str| crate::pipeline::model::PipelineStep { run_id: "r".into(), step_id: id.into(), position: 0, name: id.into(), status: "success".into(), started_at: None, finished_at: None, log: None };
    let run = PipelineRun { id: "r".into(), cluster_id: "c".into(), version: "v1".into(), kind: "deploy".into(), status: "failed".into(), started_at: String::new(), finished_at: None, error: None };
    let detail = RunDetail { run, steps: ["panel-backup", "checkout", "a", "b"].map(step).into(), continue_from: None };
    assert!(same_steps(&detail, &profile("{ id: a, run: x }, { id: b, run: y }")));
    assert!(!same_steps(&detail, &profile("{ id: a, run: x }, { id: new, run: z }, { id: b, run: y }")));
    assert!(!same_steps(&detail, &profile("{ id: b, run: y }, { id: a, run: x }")));
}
