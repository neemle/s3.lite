//! PORT OF go-src/cmd/erasure-server-pool-locks.go (416 lines)

#![warn(unused_must_use)]

mod erasure_server_pool_locks_functions;
mod erasure_server_pools;
mod lock_entry;
mod ns_lock_request;
mod constants;
mod held;
mod ns_lock_attempt;
mod attempt_failure;
mod ns_lock_acquisition;
#[cfg(test)]
mod ns_lock_acquisition_tests;
#[cfg(test)]
mod set_group_delete_tests;
mod erasure_sets_erasure_server_pool_locks1;
mod shared_delete_results;
mod set_group_delete;
mod sets_delete;

pub use erasure_server_pool_locks_functions::{ctx_with_timeout, get_ns_locks};
pub use lock_entry::LockEntry;
pub use ns_lock_request::NsLockRequest;
pub use constants::{DELETE_SET_GROUPS_DEFAULT, NS_LOCK_RETRY_WAIT, NS_LOCK_TRY_TIMEOUT};
pub use held::Held;
pub use ns_lock_attempt::NsLockAttempt;
pub use attempt_failure::AttemptFailure;
pub use ns_lock_acquisition::NsLockAcquisition;
pub use erasure_sets_erasure_server_pool_locks1::ErasureSetsErasureServerPoolLocks1;
pub use sets_delete::SetsDelete;
pub use s3lite_types::reloc::erasure::ObjectLockRequest;

