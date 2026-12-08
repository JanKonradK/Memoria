//! What host services tell the shell.

use serde_json::Value;

/// Delivers a `memoria:*` event, the channels the 0.9.x window listens on
/// (`memoria:update-progress`, `memoria:reminders`). Tauri forwards it to the
/// page; a native shell maps it onto its own signals. Must not block.
pub trait HostEvents: Send + Sync + 'static {
    fn emit(&self, channel: &str, payload: Value);
}

impl<F: Fn(&str, Value) + Send + Sync + 'static> HostEvents for F {
    fn emit(&self, channel: &str, payload: Value) {
        self(channel, payload)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    pub type Log = Arc<Mutex<Vec<(String, Value)>>>;

    /// An event sink that keeps every event, in order.
    pub fn recorder() -> (impl HostEvents + Clone, Log) {
        let seen = Log::default();
        let log = seen.clone();
        let events = move |channel: &str, payload: Value| log.lock().unwrap().push((channel.to_string(), payload));
        (events, seen)
    }

    #[test]
    fn closures_are_event_sinks() {
        let (events, seen) = recorder();
        events.emit("memoria:test", serde_json::json!({ "n": 1 }));
        assert_eq!(seen.lock().unwrap()[0].0, "memoria:test");
    }
}
