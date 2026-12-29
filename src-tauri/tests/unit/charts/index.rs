use super::*;

const INDEX: &str = r#"
apiVersion: v1
entries:
  redis:
    - { version: 1.9.0, appVersion: 7, created: "2026-01-02T03:04:05.123456789Z", urls: [redis-1.9.0.tgz], digest: ab }
    - { version: 1.10.0, appVersion: "7.4", description: Fast, home: "https://example.com", urls: [redis-1.10.0.tgz], created: "2026-02-02T03:04:05Z" }
    - { version: 2.0.0-rc.1, urls: [x] }
    - { version: 3.0.0, urls: 5 }
  only-tests: [{ version: 1.0.0-beta.1 }]
  helpers: [{ version: 1.0.0, type: library }]
  old: [{ version: 0.1.0, deprecated: true }]
"#;

#[test]
fn reads_the_newest_versions_and_survives_wrong_entries() {
    let charts = read(INDEX.as_bytes()).unwrap();
    assert_eq!(charts.iter().map(|chart| chart.name.as_str()).collect::<Vec<_>>(), ["old", "redis"]);
    assert!(charts[0].deprecated);
    let redis = &charts[1];
    assert_eq!((redis.about.as_deref(), redis.home.as_deref()), (Some("Fast"), Some("https://example.com")));
    let versions: Vec<_> = redis.versions.iter().map(|one| (one.version.as_str(), one.app_version.as_deref())).collect();
    assert_eq!(versions, [("1.10.0", Some("7.4")), ("1.9.0", Some("7"))]);
}

#[test]
fn says_when_it_is_no_chart_repository() {
    assert!(read(b"<html>not found</html>").is_err());
    assert!(read(b"apiVersion: v1\nentries: {}").unwrap_err().contains("no charts"));
}
