use serde::Serialize;
use std::sync::Arc;

/// Where backend tasks send live updates. The app hands in its `AppHandle`; tests hand in a
/// collector, so watchers and runners can be exercised without a window.
pub trait Emit: Send + Sync + 'static {
    fn emit_json(&self, event: &str, payload: serde_json::Value);
}

impl Emit for tauri::AppHandle {
    fn emit_json(&self, event: &str, payload: serde_json::Value) {
        let _ = tauri::Emitter::emit(self, event, payload);
    }
}

pub type Emitter = Arc<dyn Emit>;

pub fn emit<T: Serialize>(emitter: &Emitter, event: &str, payload: &T) {
    if let Ok(value) = serde_json::to_value(payload) {
        emitter.emit_json(event, value);
    }
}

#[cfg(test)]
pub mod testing {
    use super::Emit;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Collector {
        pub events: Mutex<Vec<(String, serde_json::Value)>>,
    }

    impl Emit for Collector {
        fn emit_json(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.to_string(), payload));
        }
    }

    impl Collector {
        pub fn named(&self, event: &str) -> Vec<serde_json::Value> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == event)
                .map(|(_, payload)| payload.clone())
                .collect()
        }
    }
}
