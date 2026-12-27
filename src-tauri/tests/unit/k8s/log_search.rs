use super::*;
use serde_json::json;

#[test]
fn a_restarted_container_is_read_twice_and_a_waiting_one_not_at_all() {
    let state = |name: &str, state: &str, restarts: i32| json!({ "name": name, "image": "i", "imageID": "", "ready": true, "restartCount": restarts, "state": { state: {} } });
    let pod: Pod = serde_json::from_value(json!({
        "metadata": { "name": "p", "namespace": "shop" },
        "status": { "containerStatuses": [state("web", "running", 2), state("side", "waiting", 0)] }
    }))
    .unwrap();
    let pods = [Arc::new(pod)];
    let names = |only: Option<&[String]>| sources(&pods, only).iter().map(|s| (s.container.clone(), s.previous)).collect::<Vec<_>>();
    assert_eq!(names(None), [("web".to_string(), false), ("web".to_string(), true)]);
    assert!(names(Some(&["other".to_string()])).is_empty());
}
