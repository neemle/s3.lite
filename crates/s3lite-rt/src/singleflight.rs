//! Duplicate call suppression (the golang.org/x/sync/singleflight idea as a native type): concurrent calls of
//! [`Group::work`] with the same key run the work once and every caller gets a clone of the result.
//!
//! The work of the first caller runs inside a [`tokio::sync::OnceCell`] of the in-flight call, so a first caller that
//! is dropped (a cancelled request) hands the work over to a waiting caller, which runs its own closure; a result is
//! never lost and never shared after it was produced (the entry leaves the group when the work is done).
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;

struct Call<V> {
    cell: OnceCell<V>,
    // Callers that joined this call after it started.
    dups: AtomicUsize,
}

/// A set of in-flight calls keyed by string. `V` is what the work produces; use a `Result` with a clonable error
/// (`s3lite_errkit::Shared`) for fallible work.
pub struct Group<V> {
    calls: Mutex<HashMap<String, Arc<Call<V>>>>,
}

impl<V> Default for Group<V> {
    fn default() -> Self {
        Group { calls: Mutex::new(HashMap::new()) }
    }
}

// Takes the call out of the group when its caller is done or gone, unless callers still wait for it to complete.
struct Leave<'a, V> {
    group: &'a Group<V>,
    key: &'a str,
    call: Arc<Call<V>>,
}

impl<V> Drop for Leave<'_, V> {
    fn drop(&mut self) {
        let mut calls = self.group.lock();
        let ours = calls.get(self.key).is_some_and(|current| Arc::ptr_eq(current, &self.call));
        // Two owners are the map and this guard: nobody else waits on an unfinished call.
        if ours && (self.call.cell.initialized() || Arc::strong_count(&self.call) <= 2) {
            calls.remove(self.key);
        }
    }
}

impl<V> Group<V> {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Call<V>>>> {
        self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<V: Clone> Group<V> {
    pub fn new() -> Self {
        Self::default()
    }

    fn join(&self, key: &str) -> Arc<Call<V>> {
        let mut calls = self.lock();
        if let Some(call) = calls.get(key) {
            call.dups.fetch_add(1, Ordering::SeqCst);
            return call.clone();
        }
        let call = Arc::new(Call { cell: OnceCell::new(), dups: AtomicUsize::new(0) });
        calls.insert(key.to_string(), call.clone());
        call
    }

    /// Runs `work` unless a call with this key is in flight, in which case it waits for that one. Returns the result
    /// and whether it was shared with another caller.
    ///
    /// The future is boxed and `Send` by construction: callers sit inside async fns of generic handlers, where the
    /// compiler would otherwise have to prove `Send` through the whole nest of their state machines.
    pub fn work<'a, F, Fut>(&'a self, key: &'a str, work: F) -> Pin<Box<dyn Future<Output = (V, bool)> + Send + 'a>>
    where
        V: Send + Sync + 'a,
        F: FnOnce() -> Fut + Send + 'a,
        Fut: Future<Output = V> + Send + 'a,
    {
        Box::pin(async move {
            let leave = Leave { group: self, key, call: self.join(key) };
            let value = leave.call.cell.get_or_init(work).await.clone();
            (value, leave.call.dups.load(Ordering::SeqCst) > 0)
        })
    }

    /// Forgets the key: the next call with it starts new work instead of waiting for the one in flight.
    pub fn forget(&self, key: &str) {
        self.lock().remove(key);
    }
}
