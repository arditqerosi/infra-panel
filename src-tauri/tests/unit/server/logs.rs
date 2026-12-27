use super::*;

#[test]
fn hits_of_all_containers_are_sorted_by_time() {
    let found = read(&format!("{CONTAINER}web\n2026-01-01T00:00:01Z error a\n2026-01-01T00:00:03Z error  c\n{CONTAINER}db\n2026-01-01T00:00:02Z error b\n{CONTAINER}quiet\n"));
    assert_eq!(found.containers, 3);
    assert_eq!(found.hits.iter().map(|h| (h.container.as_str(), h.line.as_str())).collect::<Vec<_>>(), vec![("web", "error  c"), ("db", "error b"), ("web", "error a")]);
    assert!(found.cut.is_empty());
    let many = format!("{CONTAINER}web\n{}", "2026-01-01T00:00:01Z x\n".repeat(PER_CONTAINER + 1));
    assert_eq!(read(&many).cut, vec!["web"]);
}
