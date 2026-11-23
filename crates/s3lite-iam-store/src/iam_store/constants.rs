use std::sync::LazyLock;

// IAM format file
pub const IAM_FORMAT_FILE: &str = "format.json";

pub const IAM_FORMAT_VERSION1: i64 = 1;

pub static MIN_SERVICE_ACCOUNT_EXPIRY: LazyLock<std::time::Duration> = LazyLock::new(|| 15 * std::time::Duration::from_secs(60));

pub static MAX_SERVICE_ACCOUNT_EXPIRY: LazyLock<std::time::Duration> = LazyLock::new(|| 365 * 24 * std::time::Duration::from_secs(3600));

/// How long a cache lock is awaited as a plain spin-then-park before the wait is announced to the runtime: the critical
/// sections of the cache are in-memory map updates that take microseconds.
pub(super) const CACHE_LOCK_PATIENCE: std::time::Duration = std::time::Duration::from_micros(200);
