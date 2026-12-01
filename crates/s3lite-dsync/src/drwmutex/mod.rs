//! PORT OF go-src/internal/dsync/drwmutex.go (743 lines)

#![warn(unused_must_use)]

mod cancel_func;
mod log_lock;
mod release_lock;
mod constants;
mod timeouts;
mod drw_mutex_state;
mod drw_mutex;
mod granted;
mod options;
mod lock_attempt;
mod background_release;
mod lock_refresher;
mod refresh_result;
mod lock_owner;
mod lock_request;
mod release_target;
#[cfg(test)]
mod acquire_tests;
#[cfg(test)]
mod helpers_tests;
#[cfg(test)]
mod locker_tests;
#[cfg(test)]
mod refresher_tests;
#[cfg(test)]
mod release_flow_tests;
#[cfg(test)]
mod release_tests;

pub use cancel_func::CancelFunc;
pub use log_lock::{
    force_unlock, is_locked, log, log_to, new_drw_mutex, refresh_lock, retry_interval_from_env,
    with_timeout,
};
pub use release_lock::{check_failed_unlocks, check_quorum_locked, lock, release_all, send_release};
pub use constants::{
    DEFAULT_TIMEOUTS, DRW_MUTEX_ACQUIRE_TIMEOUT, DRW_MUTEX_FORCE_UNLOCK_CALL_TIMEOUT,
    DRW_MUTEX_INFINITE, DRW_MUTEX_REFRESH_CALL_TIMEOUT, DRW_MUTEX_REFRESH_INTERVAL,
    DRW_MUTEX_UNLOCK_CALL_TIMEOUT, DSYNC_LOG, LOCK_RETRY_BACK_OFF, LOCK_RETRY_MIN_INTERVAL,
};
pub use timeouts::Timeouts;
pub(crate) use drw_mutex_state::DRWMutexState;
pub use drw_mutex::DRWMutex;
pub use granted::Granted;
pub use options::Options;
pub use lock_attempt::LockAttempt;
pub(crate) use refresh_result::RefreshResult;
pub use lock_owner::LockOwner;
pub use lock_request::LockRequest;
pub use release_target::ReleaseTarget;

