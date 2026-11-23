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

// State protected by DRWMutex.state (Go: fields writeLocks, readLocks, cancelRefresh guarded by `m sync.Mutex`).
pub(crate) struct DRWMutexState {
    pub write_locks: Vec<String>, // Array of nodes that granted a write lock
    pub read_locks: Vec<String>,  // Array of array of nodes that granted reader locks
    pub cancel_refresh: Option<CancellationToken>, // context.CancelFunc
}
