use super::*;

const SAMPLE: &str = r#"
name: qr-platform
namespaces: [platform, monitoring]
versions:
  images: [ghcr.io/acme/platform/gateway, ghcr.io/acme/platform/migrate]
pipeline:
  workdir: .
  checkout: true
  env: { ENV: prod }
  version_env: IMAGE_SHA
  lock: { namespace: platform, name: panel-deploy }
  steps:
    - { id: preflight, name: Preflight, run: infra/deploy/steps/00-preflight.sh }
    - { id: migrate, run: infra/deploy/steps/30-migrate.sh, rollback: none }
tunnels:
  - { name: Postgres, service: platform/postgres:5432, local_port: 15432 }
  - { name: Prometheus, service: monitoring/prometheus:9090, open: "http://localhost:{port}/" }
monitoring:
  prometheus: monitoring/prometheus:9090
  alertmanager: monitoring/alertmanager:9093
  panels:
    - { title: Orders per second, query: 'sum(rate(orders_submitted_total[1m]))' }
data:
  - { id: dumps, name: Database dumps, kind: command, run: 'ls -lh ~/platform-backups' }
  - id: redis-info
    name: Redis info
    kind: exec
    target: { namespace: platform, selector: app=redis }
    command: [redis-cli, info]
"#;

#[test]
fn reads_a_full_profile() {
    let profile = Profile::parse(SAMPLE).unwrap();
    assert_eq!(profile.name, "qr-platform");
    let versions = profile.versions.unwrap();
    assert_eq!((versions.source.as_str(), versions.branch.as_str(), versions.limit), ("commits", "main", 30));
    assert_eq!(versions.image_tag, "{version}");
    let pipeline = profile.pipeline.unwrap();
    assert_eq!(pipeline.steps.len(), 2);
    assert_eq!(pipeline.steps[0].label(), "Preflight");
    assert_eq!(pipeline.steps[1].label(), "migrate");
    assert_eq!(pipeline.steps[1].rollback.as_deref(), Some("none"));
    assert_eq!(profile.tunnels[0].service.port, 5432);
    assert_eq!(profile.monitoring.unwrap().prometheus.unwrap().service, "prometheus");
    assert_eq!(profile.data[1].command, vec!["redis-cli", "info"]);
}

#[test]
fn an_empty_file_is_an_empty_profile() {
    assert_eq!(Profile::parse("name: bare").unwrap().tunnels.len(), 0);
}

#[test]
fn refuses_what_would_surprise_at_deploy_time() {
    let bad = |yaml: &str| Profile::parse(yaml).unwrap_err();
    assert!(bad("pipeline: { steps: [ { id: a, run: x }, { id: a, run: y } ] }").contains("twice"));
    assert!(bad("pipeline: { steps: [ { id: 'a b', run: x } ] }").contains("letters"));
    assert!(bad("pipeline: { steps: [ { id: a, run: ' ' } ] }").contains("nothing to run"));
    assert!(bad("pipeline: { steps: [ { id: a, run: x, rollback: maybe } ] }").contains("rollback"));
    assert!(bad("pipeline: { env: { 'A;B': x }, steps: [] }").contains("environment variable"));
    assert!(bad("pipeline: { stpes: [] }").contains("does not parse"));
    assert!(bad("versions: { source: branches }").contains("commits or tags"));
    assert!(bad("data: [ { id: x, name: X, kind: exec } ]").contains("target"));
    assert!(bad("tunnels: [ { name: X, service: 'no-port' } ]").contains("does not parse"));
}

#[test]
fn reads_how_a_copy_is_made() {
    let previews = |more: &str| {
        let text = format!("previews: {{ open: [ {{ path: /, service: web, port: 80 }} ], steps: [ {{ id: deploy, run: ./x.sh }} ]{more} }}");
        Profile::parse(&text).map(|profile| profile.previews.unwrap())
    };
    let usual = previews("").unwrap();
    assert_eq!((usual.limits.memory, usual.limits.pods, usual.days), (2.0, 15, None));
    assert!(previews(", address: '{name}-shop.preview.example.com', days: 30, limits: { memory: 0.5 }").is_ok());
    for (more, why) in [
        (", address: preview.example.com", "{name}"),
        (", address: 'a.{name}.example.com'", "first part"),
        (", address: '{name}-{name}.example.com'", "once"),
        (", days: 31", "days"),
        (", limits: { memory: 0 }", "limits"),
        (", image_secret: 'Not OK'", "image_secret"),
        (", workdir: ../other", "workdir"),
        (", workdir: /etc", "workdir"),
        (", env: { 'A;B': x }", "environment variable"),
        (", stpes: []", "does not parse"),
    ] {
        let error = previews(more).unwrap_err();
        assert!(error.contains(why), "{more}: {error}");
    }
    assert!(Profile::parse("previews: { steps: [ { id: a, run: x } ] }").unwrap_err().contains("open"));
    assert!(Profile::parse("previews: { open: [ { path: /, service: web, port: 80 } ] }").unwrap_err().contains("steps"));
}

#[test]
fn secrets_are_a_folder_in_the_repository() {
    let read = |yaml: &str| Profile::parse(&format!("secrets: {{ {yaml} }}"));
    let secrets = read("folder: infra/secrets/, templates: infra/examples, create: infra/create.sh").unwrap().secrets.unwrap();
    assert_eq!((secrets.folder.as_str(), secrets.create.as_deref()), ("infra/secrets/", Some("infra/create.sh")));
    assert_eq!(read("folder: secrets").unwrap().secrets.unwrap().templates, None);
    assert_eq!(Profile::parse("name: shop").unwrap().secrets, None);
    for folder in ["''", "/", "/etc", "~/secrets", "../secrets", "infra/../../x", "a//b", "-x", "'a\\b'", "\"a\\nrm\""] {
        assert!(read(&format!("folder: {folder}")).unwrap_err().contains("secrets.folder"), "{folder}");
    }
    assert!(read("folder: a, create: \"x\\n\"").unwrap_err().contains("secrets.create"));
    assert!(read("folder: a, templates: ../b").unwrap_err().contains("secrets.templates"));
    assert!(read("templates: a").is_err());
    assert!(read("folder: a, file: b").is_err());
}
