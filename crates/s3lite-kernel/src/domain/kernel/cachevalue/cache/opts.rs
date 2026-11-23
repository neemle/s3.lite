use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// Opts contains options for the cache.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    /// When set to true, return the last cached value
    /// even if updating the value errors out.
    /// Returns the last good value AND the error.
    pub return_last_good: bool,

    /// If NoWait is set, Get() will return the last good value,
    /// if TTL has expired but 2x TTL has not yet passed,
    /// but will fetch a new value in the background.
    pub no_wait: bool,
}
