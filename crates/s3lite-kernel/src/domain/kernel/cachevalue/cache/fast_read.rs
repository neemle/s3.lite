use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// FastRead - how the cached value can be served without taking the update lock.
pub(super) enum FastRead<T> {
    /// Within ttl.
    Fresh(T),
    /// Past ttl but within 2x ttl and NoWait is set: serve it and refresh in the background.
    Stale(T),
    /// Nothing usable cached.
    Miss,
}
