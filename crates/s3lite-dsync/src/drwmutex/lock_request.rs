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

/// Who asks for a lock: the request id, where from, and whether it is a read lock.
#[derive(Debug, Clone, Copy)]
pub struct LockRequest<'a> {
    pub id: &'a str,
    pub source: &'a str,
    pub is_read_lock: bool,
}
