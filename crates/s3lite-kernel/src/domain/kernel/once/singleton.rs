//! PORT OF go-src/internal/once/singleton.go (46 lines)
#![warn(unused_must_use)]
use std::sync::Arc;

#[cfg(test)]
mod tests;

// Singleton contains a single value that will be set at some point.
// The value can be retrieved with Get.
// (`set` channel close == tokio watch flag; `v` is *T == Option<Arc<T>>)
pub struct Singleton<T: ?Sized> {
    value: parking_lot::Mutex<Option<Arc<T>>>,
    set: tokio::sync::watch::Sender<bool>,
}

// NewSingleton creates a new unset singleton.
pub fn new_singleton<T: ?Sized>() -> Singleton<T> {
    let (sender, _rx) = tokio::sync::watch::channel(false);
    Singleton { set: sender, value: parking_lot::Mutex::new(None) }
}

impl<T: ?Sized> Singleton<T> {
    // Get will return the singleton value.
    pub async fn get_value(&self) -> Option<Arc<T>> {
        let mut receiver = self.set.subscribe();
        let _ = receiver.wait_for(|ready| *ready).await; // <-s.set
        self.value.lock().clone()
    }

    // GetNonBlocking will return the singleton value or nil if not set yet.
    pub fn get_non_blocking(&self) -> Option<Arc<T>> {
        if *self.set.borrow() {
            self.value.lock().clone()
        } else {
            None
        }
    }

    // IsSet will return whether the singleton has been set.
    pub fn is_set(&self) -> bool {
        *self.set.borrow()
    }

    // Set the value and unblock all Get requests.
    // This may only be called once, a second call will panic.
    pub fn set(&self, value: Option<Arc<T>>) {
        let mut current = self.value.lock();
        // close(s.set) panics when closed twice
        if *self.set.borrow() {
            panic!("close of closed channel");
        }
        *current = value;
        self.set.send_replace(true);
    }
}
