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
use crate::drwmutex::log_lock::retry_interval_from_env;
use crate::drwmutex::timeouts::Timeouts;

// Indicator if logging is enabled.
// Check for S3LITE_DSYNC_TRACE env variable, if set logging will be enabled for failed REST operations.
// The name is read under every spelling (`_S3LITE_`, and the legacy aliases, see s3lite_kernel::pkg::envname).
pub static DSYNC_LOG: LazyLock<bool> =
    LazyLock::new(|| s3lite_kernel::pkg::envname::var("_S3LITE_DSYNC_TRACE").unwrap_or_else(|| "0".to_string()) == "1");

// Retry unit interval
pub static LOCK_RETRY_MIN_INTERVAL: LazyLock<Duration> =
    LazyLock::new(|| retry_interval_from_env(&s3lite_kernel::pkg::envname::var("_S3LITE_LOCK_RETRY_INTERVAL").unwrap_or_default()));

pub static LOCK_RETRY_BACK_OFF: LazyLock<Box<dyn Fn(&mut dyn rand::Rng, u32) -> Duration + Send + Sync>> = LazyLock::new(|| {
    backoff_wait(
        *LOCK_RETRY_MIN_INTERVAL,
        Duration::from_millis(100),
        Duration::from_secs(5),
    )
});

// dRWMutexAcquireTimeout - default tolerance limit to wait for lock acquisition before.
pub const DRW_MUTEX_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(1);

// 1 second.

// dRWMutexRefreshTimeout - default timeout for the refresh call
pub const DRW_MUTEX_REFRESH_CALL_TIMEOUT: Duration = Duration::from_secs(5);

// dRWMutexUnlockTimeout - default timeout for the unlock call
pub const DRW_MUTEX_UNLOCK_CALL_TIMEOUT: Duration = Duration::from_secs(30);

// dRWMutexForceUnlockTimeout - default timeout for the unlock call
pub const DRW_MUTEX_FORCE_UNLOCK_CALL_TIMEOUT: Duration = Duration::from_secs(30);

// dRWMutexRefreshInterval - default the interval between two refresh calls
pub const DRW_MUTEX_REFRESH_INTERVAL: Duration = Duration::from_secs(10);

// 1<<63 - 1 (nanoseconds)
pub const DRW_MUTEX_INFINITE: Duration = Duration::from_nanos(i64::MAX as u64);

// DefaultTimeouts contains default timeouts.
pub const DEFAULT_TIMEOUTS: Timeouts = Timeouts {
    acquire: DRW_MUTEX_ACQUIRE_TIMEOUT,
    refresh_call: DRW_MUTEX_REFRESH_CALL_TIMEOUT,
    unlock_call: DRW_MUTEX_UNLOCK_CALL_TIMEOUT,
    force_unlock_call: DRW_MUTEX_FORCE_UNLOCK_CALL_TIMEOUT,
};
