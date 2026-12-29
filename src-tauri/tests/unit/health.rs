use super::*;

fn wrong(ids: &[&str]) -> BTreeMap<String, String> {
    ids.iter().map(|id| (id.to_string(), format!("{id} is down"))).collect()
}

#[test]
fn only_lasting_news_is_told_and_only_once() {
    let mut tracker = Tracker::default();
    assert!(tracker.news(&wrong(&["old"])).is_empty(), "already wrong at the start");
    assert!(tracker.news(&wrong(&["old", "a", "blip"])).is_empty(), "seen once");
    assert_eq!(tracker.news(&wrong(&["old", "a"])), vec!["a is down"]);
    assert!(tracker.news(&wrong(&["old", "a"])).is_empty(), "told already");
    assert!(tracker.news(&wrong(&[])).is_empty());
    assert!(tracker.news(&wrong(&["a"])).is_empty());
    assert_eq!(tracker.news(&wrong(&["a"])), vec!["a is down"], "it came back");
}

#[test]
fn what_nobody_could_look_at_is_not_told_twice() {
    let down = BTreeMap::from([("a".to_string(), "a is down".to_string())]);
    let mut tracker = Tracker::default();
    tracker.news(&BTreeMap::new());
    tracker.news(&down);
    assert_eq!(tracker.news(&down).len(), 1);
    tracker.news_except(&BTreeMap::new(), &HashSet::from(["a".to_string()]));
    assert!(tracker.news(&down).is_empty() && tracker.news(&down).is_empty());
}
