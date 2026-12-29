use super::*;

#[test]
fn finds_the_source_of_one_release() {
    let map: ConfigMap = serde_norway::from_str(
        r#"{ data: { web: '{"source":"https://charts.example.com","chart":"nginx"}', odd: 'hunter2', login: '{"source":"https://me:hunter2@charts.example.com","chart":"x"}' } }"#,
    )
    .unwrap();
    let web = HelmSource { source: "https://charts.example.com".into(), chart: "nginx".into() };
    assert_eq!(source_of(Some(&map), "web").unwrap(), Some(web));
    assert_eq!(source_of(Some(&map), "other").unwrap(), None);
    assert_eq!(source_of(None, "web").unwrap(), None);
    assert!(!source_of(Some(&map), "odd").unwrap_err().contains("hunter2"));
    assert!(!source_of(Some(&map), "login").unwrap().unwrap().source.contains("hunter2"));
}
