use super::*;

#[test]
fn parses_the_short_form() {
    let parsed: ServiceRef = "monitoring/prometheus:9090".parse().unwrap();
    assert_eq!(parsed.namespace, "monitoring");
    assert_eq!(parsed.service, "prometheus");
    assert_eq!(parsed.port, 9090);
    assert_eq!(parsed.to_string(), "monitoring/prometheus:9090");
    assert_eq!(
        "platform/pod/postgres-0:5432".parse::<ServiceRef>().unwrap().service,
        "pod/postgres-0"
    );
}

#[test]
fn refuses_incomplete_targets() {
    assert!("prometheus:9090".parse::<ServiceRef>().is_err());
    assert!("monitoring/prometheus".parse::<ServiceRef>().is_err());
    assert!("monitoring/prometheus:http".parse::<ServiceRef>().is_err());
}

#[test]
fn reads_both_yaml_forms() {
    let short: ServiceRef = serde_norway::from_str("platform/postgres:5432").unwrap();
    let long: ServiceRef =
        serde_norway::from_str("{ namespace: platform, service: postgres, port: 5432 }").unwrap();
    assert_eq!(short, long);
}
