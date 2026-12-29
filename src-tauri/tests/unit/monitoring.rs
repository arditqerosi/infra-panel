use super::*;

#[test]
fn reads_a_range_answer_and_drops_what_cannot_be_drawn() {
    let answer = json!({
        "status": "success",
        "data": { "resultType": "matrix", "result": [
            { "metric": { "pod": "ordering-1" }, "values": [[1766400000, "1.5"], [1766400015, "NaN"], [1766400030, "2"]] }
        ]}
    });
    let series = parse_range(&answer).unwrap();
    assert_eq!(series[0].labels["pod"], "ordering-1");
    assert_eq!(series[0].points, vec![(1766400000.0, 1.5), (1766400030.0, 2.0)]);
    assert_eq!(
        parse_range(&json!({ "status": "error", "error": "parse error" })).unwrap_err(),
        "parse error"
    );
}

#[test]
fn reads_alerts_newest_first() {
    let alerts = parse_alerts(&json!([
        { "fingerprint": "a", "labels": { "alertname": "PodDown", "severity": "critical" },
          "annotations": { "summary": "ordering is down" }, "status": { "state": "active" }, "startsAt": "2026-12-22T10:00:00Z" },
        { "fingerprint": "b", "labels": { "alertname": "DiskFull" },
          "annotations": {}, "status": { "state": "suppressed" }, "startsAt": "2026-12-22T11:00:00Z" }
    ]));
    assert_eq!(alerts[0].name, "DiskFull");
    assert_eq!((alerts[0].severity.as_str(), alerts[0].state.as_str()), ("none", "suppressed"));
    assert_eq!(alerts[1].summary, "ordering is down");
}

#[test]
fn reads_the_neighbour_pages_from_the_link_header() {
    let link = r#"<http://x/api/0/issues/?cursor=p1>; rel="previous"; results="false"; cursor="p1", <http://x/api/0/issues/?cursor=n1>; rel="next"; results="true"; cursor="n1""#;
    assert_eq!(link_cursor(link, "next"), Some("n1".to_string()));
    // A page the tracker names but says is empty is no page.
    assert_eq!(link_cursor(link, "previous"), None);
    assert_eq!(link_cursor("", "next"), None);
}

#[test]
fn typed_text_becomes_a_match_anywhere_in_the_title() {
    assert_eq!(issue_query("  "), "is:unresolved");
    assert_eq!(issue_query("stoc"), "is:unresolved stoc*");
    assert_eq!(issue_query(" job_failed:  \"stock\" "), "is:unresolved job_failed stock*");
}

#[test]
fn reads_issues_from_sentry_and_glitchtip() {
    let issues = parse_issues(&json!([
        { "id": "12", "title": "TypeError", "culprit": "orders.ts", "level": "error", "count": "40",
          "firstSeen": "a", "lastSeen": "b", "project": { "slug": "ordering" } },
        { "id": 13, "title": "Timeout", "count": 3 }
    ]));
    assert_eq!((issues[0].id.as_str(), issues[0].count, issues[0].project.as_str()), ("12", 40, "ordering"));
    assert_eq!((issues[1].id.as_str(), issues[1].count, issues[1].level.as_str()), ("13", 3, "error"));
}

#[test]
fn a_project_sees_only_the_alerts_of_its_namespaces() {
    let alerts = || parse_alerts(&json!([
        { "fingerprint": "a", "labels": { "alertname": "PodDown", "namespace": "shop" }, "annotations": {}, "status": { "state": "active" }, "startsAt": "" },
        { "fingerprint": "b", "labels": { "alertname": "PodDown", "namespace": "taxi" }, "annotations": {}, "status": { "state": "active" }, "startsAt": "" },
        { "fingerprint": "c", "labels": { "alertname": "DiskFull" }, "annotations": {}, "status": { "state": "active" }, "startsAt": "" }
    ]));
    let owner = Cluster { namespaces: Some("shop".into()), ..crate::live_tests::cluster() };
    assert_eq!(only_own(&owner, alerts()).len(), 3, "the cluster sees all");
    let own = only_own(&owner.clone().reached_like(&owner), alerts());
    assert_eq!(own.iter().map(|a| a.fingerprint.as_str()).collect::<Vec<_>>(), ["a"]);
}
