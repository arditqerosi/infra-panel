use super::*;
use flate2::{write::GzEncoder, Compression};
use std::io::Write;

/// As Helm writes it: JSON, gzip, base64.
pub fn encode(json: &str) -> String {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(json.as_bytes()).unwrap();
    STANDARD.encode(gzip.finish().unwrap())
}

pub const RECORD: &str = r#"{"name":"web","info":{"status":"deployed","last_deployed":"2026-01-02T03:04:05Z","description":"Two copies","notes":"hunter2"},
        "chart":{"metadata":{"name":"nginx","version":"1.2.3","appVersion":"1.29"},"values":{"password":"hunter2"}},
        "config":{"password":"hunter2","replicas":2},"manifest":"kind: Secret # hunter2"}"#;

fn secret(data: &str) -> Option<Secret> {
    let data = [("release".to_string(), k8s_openapi::ByteString(data.as_bytes().to_vec()))];
    Some(Secret { data: Some(data.into()), ..Default::default() })
}

#[test]
fn returns_the_chart_and_nothing_secret() {
    for data in [encode(RECORD), STANDARD.encode(RECORD)] {
        let release = fill_in(HelmRelease::default(), secret(&data).as_ref());
        assert_eq!(release.chart.as_deref(), Some("nginx"));
        assert_eq!(release.app_version.as_deref(), Some("1.29"));
        assert_eq!((release.state.as_str(), release.problem.as_ref()), ("deployed", None));
        assert_eq!(release.description.as_deref(), Some("Two copies"));
        assert!(!serde_json::to_string(&release).unwrap().contains("hunter2"));
    }
}

#[test]
fn a_bad_record_is_reported_without_its_content() {
    let wrong = encode(r#"{"info":"hunter2","chart":"hunter2"}"#);
    for data in ["%%", &wrong, &STANDARD.encode([&GZIP[..], b"hunter2"].concat())] {
        let problem = fill_in(HelmRelease::default(), secret(data).as_ref()).problem.unwrap();
        assert!(!problem.contains("hunter2"), "{problem}");
    }
    assert!(fill_in(HelmRelease::default(), None).problem.is_some());
}

#[test]
fn a_small_secret_cannot_fill_the_memory() {
    let bomb = encode(&" ".repeat(MAX_UNPACKED as usize + 1000));
    assert!(bomb.len() < 1 << 20);
    assert!(decode::<Record>(bomb.as_bytes()).err().unwrap().contains("larger than 32 MiB"));
}

#[test]
fn only_the_newest_revision_counts() {
    let named = |name: &str, labels: &str| -> ObjectMeta {
        serde_norway::from_str(&format!("{{ name: {name}, namespace: shop, labels: {labels} }}")).unwrap()
    };
    let secrets = [
        named("sh.helm.release.v1.web.v9", "{ name: web, version: '9', status: superseded }"),
        named("sh.helm.release.v1.web.v10", "{ name: web, version: '10', status: failed }"),
        named("sh.helm.release.v1.db.v2", "{}"),
    ];
    let found = latest(&secrets, None);
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].1.name.as_str(), found[0].1.revision), ("db", 2));
    assert_eq!((found[1].0.as_str(), found[1].1.state.as_str()), ("sh.helm.release.v1.web.v10", "failed"));
    assert!(latest(&secrets, Some(&["other".to_string()])).is_empty());
}
