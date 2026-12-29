use super::*;
use crate::events::testing::Collector;

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Work {
    server_id: String,
    status: Status,
}

impl Run for Work {
    const EVENT: &'static str = "work";
    fn server_id(&self) -> &str {
        &self.server_id
    }
    fn status(&self) -> Status {
        self.status
    }
}

fn work(server_id: &str) -> Work {
    Work { server_id: server_id.into(), status: Status::Running }
}

#[test]
fn only_one_run_per_server() {
    let runs = Runs::new();
    assert!(runs.claim(work("a")) && !runs.claim(work("a")) && runs.claim(work("b")));
    runs.release("a");
    assert!(!runs.is_running("a") && runs.is_running("b"));
    assert!(runs.claim(work("a")));
}

#[test]
fn a_run_that_ended_is_still_known_and_makes_room() {
    let (runs, app) = (Runs::new(), Collector::default());
    assert!(runs.claim(work("a")));
    runs.update(&app, "a", |run| run.status = Status::Failed);
    assert_eq!(runs.known("a").unwrap().status, Status::Failed);
    assert!(!runs.is_running("a") && runs.claim(work("a")));
}

#[test]
fn only_a_change_is_told() {
    let (runs, app) = (Runs::new(), Collector::default());
    assert!(runs.claim(work("a")));
    runs.update(&app, "a", |_| {});
    runs.update(&app, "nobody", |run| run.status = Status::Failed);
    assert!(app.events.lock().unwrap().is_empty());
    runs.update(&app, "a", |run| run.status = Status::Success);
    let events = app.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0], ("work".to_string(), serde_json::json!({ "server_id": "a", "status": "success" })));
}
