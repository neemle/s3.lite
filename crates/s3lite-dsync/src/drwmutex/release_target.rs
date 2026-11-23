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

/// How granted locks are released: for whom, read or write lock, which resources, and how many lockers may keep their
/// entry (`tolerance`) for the release to still count as successful.
#[derive(Debug, Clone)]
pub struct ReleaseTarget {
    pub owner: String,
    pub is_read_lock: bool,
    pub names: Vec<String>,
    pub tolerance: isize,
}
