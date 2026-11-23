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

// Timeouts are timeouts for specific operations.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timeouts {
    // Acquire - tolerance limit to wait for lock acquisition before.
    pub acquire: Duration,

    // RefreshCall - timeout for the refresh call
    pub refresh_call: Duration,

    // UnlockCall - timeout for the unlock call
    pub unlock_call: Duration,

    // ForceUnlockCall - timeout for the force unlock call
    pub force_unlock_call: Duration,
}
