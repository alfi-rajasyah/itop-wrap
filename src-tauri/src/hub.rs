//! The one place snapshots leave Rust (contract.md §2). A model calls `publish` whenever anything a
//! view reads has changed; the hub keeps the latest snapshot per model id for `get_snapshot` and
//! hands it to the sink, which in the app emits the `snapshot` event to every window.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

/// Where published snapshots go. The app's sink emits a Tauri event; tests record them.
pub trait SnapshotSink: Send + Sync {
    fn emit(&self, model: &str, snapshot: &Value);
}

/// A sink that drops everything, for tests that only read `Hub::get`.
pub struct NoSink;
impl SnapshotSink for NoSink {
    fn emit(&self, _: &str, _: &Value) {}
}

/// Records every emission in order, for tests that check intermediate states (spinners).
#[derive(Default)]
pub struct RecordingSink(Mutex<Vec<(String, Value)>>);
impl RecordingSink {
    pub fn take(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}
impl SnapshotSink for RecordingSink {
    fn emit(&self, model: &str, snapshot: &Value) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((model.to_owned(), snapshot.clone()));
    }
}

#[derive(Clone)]
pub struct Hub {
    sink: Arc<dyn SnapshotSink>,
    latest: Arc<Mutex<HashMap<String, Value>>>,
    /// Set on a session's hub (see [`Hub::gated`]) once that session's workspace stopped.
    closed: Option<Arc<AtomicBool>>,
}

impl Hub {
    pub fn new(sink: Arc<dyn SnapshotSink>) -> Self {
        Self {
            sink,
            latest: Arc::default(),
            closed: None,
        }
    }

    /// The same hub for one signed-in session's models: after [`Hub::close`] its publishes are
    /// dropped, so a task still running for a stopped workspace can't bring back the previous
    /// user's snapshots (clearing still works).
    pub fn gated(&self) -> Hub {
        Hub {
            sink: self.sink.clone(),
            latest: self.latest.clone(),
            closed: Some(Arc::new(AtomicBool::new(false))),
        }
    }

    /// Stops this session's publishes for good.
    pub fn close(&self) {
        if let Some(closed) = &self.closed {
            closed.store(true, Ordering::SeqCst);
        }
    }

    /// Whether [`Hub::close`] was called on this session's hub.
    pub fn is_closed(&self) -> bool {
        self.closed
            .as_ref()
            .is_some_and(|c| c.load(Ordering::SeqCst))
    }

    /// Stores and emits `snapshot` for `model`. An unchanged snapshot is not emitted again, so
    /// models can publish after every step without flooding the windows. Storing and emitting
    /// happen under one lock, so the windows get snapshots in the order they were stored.
    pub fn publish<T: Serialize>(&self, model: &str, snapshot: &T) {
        let value = match serde_json::to_value(snapshot) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("hub: {model} snapshot didn't serialize: {e}");
                return;
            }
        };
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_closed() || latest.get(model) == Some(&value) {
            return;
        }
        latest.insert(model.to_owned(), value.clone());
        self.sink.emit(model, &value);
    }

    /// The model stopped existing (sign-out): its snapshot becomes `null`.
    pub fn clear(&self, model: &str) {
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.remove(model).is_some() {
            self.sink.emit(model, &Value::Null);
        }
    }

    /// Every model id that currently has a snapshot.
    pub fn models(&self) -> Vec<String> {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    /// The latest snapshot, or `null` when the model doesn't exist.
    pub fn get(&self, model: &str) -> Value {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(model)
            .cloned()
            .unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn hub() -> (Hub, Arc<RecordingSink>) {
        let sink = Arc::new(RecordingSink::default());
        (Hub::new(sink.clone()), sink)
    }

    #[test]
    fn an_unchanged_snapshot_is_not_emitted_again() {
        let (hub, sink) = hub();
        hub.publish("timer", &json!({"counter": "00:00:01"}));
        hub.publish("timer", &json!({"counter": "00:00:01"}));
        assert_eq!(
            sink.take(),
            vec![("timer".to_owned(), json!({"counter": "00:00:01"}))]
        );
        assert_eq!(hub.get("timer"), json!({"counter": "00:00:01"}));
    }

    #[test]
    fn a_changed_snapshot_is_emitted_and_stored() {
        let (hub, sink) = hub();
        hub.publish("timer", &json!({"counter": "00:00:01"}));
        hub.publish("timer", &json!({"counter": "00:00:02"}));
        assert_eq!(sink.take().len(), 2);
        assert_eq!(hub.get("timer"), json!({"counter": "00:00:02"}));
    }

    #[test]
    fn emissions_keep_the_publish_order() {
        let (hub, sink) = hub();
        hub.publish("shell", &json!(1));
        hub.publish("timer", &json!(2));
        hub.publish("shell", &json!(3));
        hub.publish("menubar", &json!(4));
        let order: Vec<(String, Value)> = sink.take();
        assert_eq!(
            order,
            vec![
                ("shell".to_owned(), json!(1)),
                ("timer".to_owned(), json!(2)),
                ("shell".to_owned(), json!(3)),
                ("menubar".to_owned(), json!(4)),
            ]
        );
    }

    #[test]
    fn a_closed_session_hub_drops_publishes_but_still_clears() {
        let (hub, sink) = hub();
        let session = hub.gated();
        session.publish("timer", &json!(1));
        assert!(!session.is_closed());
        session.close();
        assert!(session.is_closed());
        assert!(!hub.is_closed(), "only the session's hub is closed");
        session.publish("timer", &json!(2));
        session.publish("menubar", &json!(3));
        assert_eq!(session.get("timer"), json!(1));
        assert_eq!(session.get("menubar"), Value::Null);
        session.clear("timer");
        assert_eq!(hub.get("timer"), Value::Null);
        assert_eq!(
            sink.take(),
            vec![
                ("timer".to_owned(), json!(1)),
                ("timer".to_owned(), Value::Null),
            ]
        );
        // The app's own hub (session, …) keeps publishing.
        hub.publish("session", &json!(4));
        assert_eq!(sink.take(), vec![("session".to_owned(), json!(4))]);
    }

    #[test]
    fn clearing_a_missing_model_emits_nothing() {
        let (hub, sink) = hub();
        hub.clear("timer");
        assert!(sink.take().is_empty());
        assert!(hub.models().is_empty());
    }
}
