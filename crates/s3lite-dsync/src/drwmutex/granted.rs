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
use crate::drwmutex::log_lock::is_locked;

// Granted - represents a structure of a granted lock.
#[derive(Debug, Clone, Default)]
pub struct Granted {
    pub index: usize,
    pub lock_uid: String, // Locked if set with UID string, unlocked if empty
}

impl Granted {
pub fn is_locked(&self) -> bool {
        is_locked(&self.lock_uid)
    }
}
