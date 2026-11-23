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

// Options lock options.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub timeout: Duration,
    // TODO(port): Go RetryInterval is a signed Duration; `< 0` (give up after first attempt) is not representable.
    pub retry_interval: Duration,
}
