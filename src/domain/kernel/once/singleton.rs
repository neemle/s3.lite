//! PORT OF go-src/internal/once/singleton.go (46 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Singleton contains a single value that will be set at some point.
// The value can be retrieved with Get.
// (`set` channel close == tokio watch flag; `v` is *T == Option<Arc<T>>)
pub struct Singleton<T> {
    v: parking_lot::Mutex<Option<Arc<T>>>,
    set: tokio::sync::watch::Sender<bool>,
}

// NewSingleton creates a new unset singleton.
pub fn NewSingleton<T>() -> Singleton<T> {
    let (tx, _rx) = tokio::sync::watch::channel(false);
    Singleton { set: tx, v: parking_lot::Mutex::new(None) }
}

impl<T> Singleton<T> {
    // Get will return the singleton value.
    pub async fn Get(&self) -> Option<Arc<T>> {
        let mut rx = self.set.subscribe();
        let _ = rx.wait_for(|b| *b).await; // <-s.set
        self.v.lock().clone()
    }

    // GetNonBlocking will return the singleton value or nil if not set yet.
    pub fn GetNonBlocking(&self) -> Option<Arc<T>> {
        if *self.set.borrow() {
            self.v.lock().clone()
        } else {
            None
        }
    }

    // IsSet will return whether the singleton has been set.
    pub fn IsSet(&self) -> bool {
        *self.set.borrow()
    }

    // Set the value and unblock all Get requests.
    // This may only be called once, a second call will panic.
    pub fn Set(&self, v: Option<Arc<T>>) {
        *self.v.lock() = v;
        // close(s.set) panics when closed twice
        if *self.set.borrow() {
            panic!("close of closed channel");
        }
        self.set.send_replace(true);
    }
}
