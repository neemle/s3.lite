use std::time::Duration;

// Reject new lock requests immediately when this many are queued
// for the local lock mutex.
// We do not block unlocking or maintenance, but they add to the count.
// The limit is set to allow for bursty behavior,
// but prevent requests to overload the server completely.
// Rejected clients are expected to retry.
pub const LOCK_MUTEX_WAIT_LIMIT: i32 = 1000;

// A short listing recovery read or conflicting writer may finish before the
// rejected request retries. Recheck once in the same request, sharing a bound
// for timers outside the mutex. This is not a queue and gives neither priority.
pub const LISTING_LOCK_WAIT: Duration = Duration::from_millis(2);

pub const LISTING_LOCK_WAIT_LIMIT: i64 = 64;
