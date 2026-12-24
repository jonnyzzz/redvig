//! Stops a tool call from another thread: MCP `notifications/cancelled`
//! (specs/cli/README.md, § redvig mcp).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

type Action = Box<dyn FnOnce() + Send>;

/// Shared by a call and by whoever may cancel it.
#[derive(Clone, Default)]
pub struct Cancel(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    cancelled: bool,
    action: Option<Action>,
}

impl Cancel {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cancelled(&self) -> bool {
        self.state().cancelled
    }

    /// What wakes a call that waits for something; runs at once if the call is already cancelled.
    pub fn on_cancel(&self, action: impl FnOnce() + Send + 'static) {
        let mut state = self.state();
        if !state.cancelled {
            state.action = Some(Box::new(action));
            return;
        }
        drop(state);
        action();
    }

    pub fn cancel(&self) {
        let action = {
            let mut state = self.state();
            state.cancelled = true;
            state.action.take()
        };
        if let Some(action) = action {
            action();
        }
    }
}

/// The calls of an MCP session that run now, by request ID as JSON: `1` and `"1"` are two requests.
#[derive(Default)]
pub struct Calls(Mutex<HashMap<String, Cancel>>);

impl Calls {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Cancel>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn start(&self, id: &Value) -> Cancel {
        let cancel = Cancel::default();
        self.map().insert(id.to_string(), cancel.clone());
        cancel
    }

    pub fn end(&self, id: &Value) {
        self.map().remove(&id.to_string());
    }

    /// Does nothing for a call that has ended, as MCP asks.
    pub fn cancel(&self, id: &Value) {
        let call = self.map().get(&id.to_string()).cloned();
        if let Some(call) = call {
            call.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn cancels_the_named_call_once() {
        let calls = Calls::default();
        let (one, text) = (calls.start(&json!(1)), calls.start(&json!("1")));
        let count = Arc::new(AtomicUsize::new(0));
        let action = |count: &Arc<AtomicUsize>| {
            let count = count.clone();
            move || {
                count.fetch_add(1, Ordering::Relaxed);
            }
        };
        one.on_cancel(action(&count));
        calls.cancel(&json!(2));
        assert!(!one.cancelled());
        calls.cancel(&json!(1));
        calls.cancel(&json!(1));
        assert!(one.cancelled() && !text.cancelled());
        assert_eq!(count.load(Ordering::Relaxed), 1);
        // Registered too late, for example because the call was still compiling.
        one.on_cancel(action(&count));
        assert_eq!(count.load(Ordering::Relaxed), 2);

        calls.end(&json!("1"));
        calls.cancel(&json!("1"));
        assert!(!text.cancelled());
    }
}
