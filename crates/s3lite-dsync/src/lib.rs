//! s3lite-dsync (rank R2): the distributed read/write mutex of the cluster (Go package `internal/dsync`). A
//! `DRWMutex` takes a lock on a set of resource names by asking every locker of the cluster (`NetLocker`) and
//! succeeds when a quorum grants it; it then refreshes the lock in the background and releases it
//! asynchronously. The crate depends on no other s3lite crate: lockers are plugged in through the `NetLocker`
//! trait (the REST client of a remote node and the in-process local locker implement it in the root crate).
//!
//! # Public contract
//! Downstream crates import exactly the items below (the module tree is flat; the application crate `s3lite-services` keeps the old path
//! `crate::internal::dsync` with `pub use s3lite_dsync as dsync;`, and `ports::locking::NetLocker` re-exports the
//! trait). Names keep the Go spelling.
//!
//! * [`NetLocker`]: the port. Async `RLock`, `Lock`, `RUnlock`, `Unlock`, `Refresh`, `ForceUnlock` taking a
//!   `CancellationToken` and a [`LockArgs`] and returning `Result<bool>` (`Ok(true)` granted / released /
//!   refreshed, `Ok(false)` refused or unknown, `Err` the locker could not be asked), plus `String` (endpoint
//!   name), `Close`, `IsOnline`, `IsLocal`. Implementations must not block the executor; a panic inside a
//!   locker is not caught by this crate (see "Panics").
//! * [`Dsync`] { `GetLockers`, `Timeouts` }: `GetLockers` returns the current lockers (`None` = offline slot)
//!   and the owner id of this node, it is called on every operation so the set may change; [`Timeouts`]
//!   (`Acquire`, `RefreshCall`, `UnlockCall`, `ForceUnlockCall`) with [`DefaultTimeouts`] (1 s, 5 s, 30 s, 30 s).
//! * [`DRWMutex`] built with [`NewDRWMutex`]`(Arc<Dsync>, names)` (names are sorted; one mutex per lock
//!   acquisition, not shared between concurrent callers): `Lock`/`RLock` block until granted, `GetLock`/`GetRLock`
//!   give up after [`Options`]`.Timeout` (retry every `RetryInterval`, zero = randomised back-off of
//!   [`backoffWait`]) or when the given token is cancelled and take an optional lock-loss callback;
//!   `Unlock`/`RUnlock` release asynchronously (they need a tokio runtime and panic when no lock is active).
//! * [`LockArgs`], [`LockResp`], [`ResponseCode`] and `RespOK`..`RespErr`: the lock RPC messages. Serde field
//!   names are the wire names (`UID`, `Resources`, `Owner`, `Source`, `Quorum`; `Code`, `Err`) and an encoder
//!   always writes all keys (MessagePack maps, byte compatible with the Go build).
//! * Helpers that the building blocks are made of and that stay public: [`lock`], [`refreshLock`],
//!   [`forceUnlock`], [`releaseAll`], [`sendRelease`], [`checkQuorumLocked`], [`checkFailedUnlocks`],
//!   [`WithTimeout`]/[`CancelFunc`] (Go `context.WithTimeout`), [`backoffWait`], [`lockedRandSource`], [`log`] /
//!   [`logTo`].
//!
//! # Semantics
//! * Quorum: with `n` lockers, tolerance is `n / 2` and a read lock needs `n - tolerance` grants; a write lock
//!   needs one more when that equals the tolerance (even `n`) so that two writers can never both win. Missing
//!   (`None`) and failing lockers count as refusals; a failed attempt releases the partial grants.
//! * Late grants (a locker answering after the decision, or after `Timeouts.Acquire`) are released in the background.
//! * Refresh: after a grant a task refreshes the lock on all lockers every 10 s. A locker that answers "not
//!   found" counts as lost, an unreachable locker (error, timeout, `None`) counts as neither. When more than
//!   `n - quorum` lockers lost the lock, the lock is force-unlocked everywhere and the lock-loss callback runs
//!   once. `Unlock` stops the refresh. Lockers are expected to expire entries that are not refreshed.
//! * Unlock: retried (with a random pause up to `_S3LITE_LOCK_RETRY_INTERVAL` ms, default 250) until at most the
//!   tolerance of lockers still hold the entry, and abandoned after `Timeouts.UnlockCall`; the entries then expire
//!   at the lockers. Time is tokio's clock, so a paused test clock drives all of it.
//! * Not representable (Go parity gap): a negative `RetryInterval` ("give up after the first attempt").
//!
//! # Panics
//! `Unlock`/`RUnlock` without a held lock, [`backoffWait`] with a unit above one hour and an unparsable
//! `_S3LITE_LOCK_RETRY_INTERVAL` panic on purpose (run-time errors in Go too). The mutex state lives behind a
//! `parking_lot` mutex and is never poisoned. A locker that panics while being asked for a lock or a refresh is
//! isolated in its own task and counted as a refusal; a panic while releasing inside a failed `GetLock` reaches
//! the caller of that call, and one inside the background unlock task ends that task (the entries then expire).
//! A panicking lock-loss callback ends the refresh task after the locks were cleaned.
//!
//! # Global state
//! Read once from the environment: `_S3LITE_DSYNC_TRACE=1` (trace lines to stdout), `_S3LITE_LOCK_RETRY_INTERVAL`
//! (ms); the derived statics are `dsyncLog`, `lockRetryMinInterval`, `lockRetryBackOff`. No other process-wide state.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod drwmutex;
mod prelude;
pub use drwmutex::*;
mod dsync;
pub use dsync::*;
mod lock_args;
pub use lock_args::*;
#[cfg(any())] // msgp-generated serializer: replace with serde/rmp derive on the types
mod lock_args_gen;
#[cfg(any())] // msgp-generated serializer: replace with serde/rmp derive on the types
pub use lock_args_gen::*;
mod locked_rand;
pub use locked_rand::*;
mod locker;
pub use locker::*;
mod utils;
pub use utils::*;
