use parking_lot::Mutex as PMutex;
use crate::dsync::Dsync;
use crate::utils::backoff_wait;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::lock_args::LockArgs;
use crate::locker::NetLocker;
use rand::RngExt;
use anyhow::anyhow;
use crate::prelude::Result;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

// ---- context helpers (Go: context.WithTimeout / context.CancelFunc) ----

/// Dropping a CancelFunc cancels its context (Go: `defer cancel()`); CancelFunc::call() cancels explicitly.
pub struct CancelFunc(pub CancellationToken);

impl CancelFunc {
pub fn call(&self) {
        self.0.cancel();
    }
}

impl Drop for CancelFunc {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
