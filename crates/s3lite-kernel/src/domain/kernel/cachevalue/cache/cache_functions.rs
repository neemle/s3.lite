use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use crate::domain::kernel::cachevalue::cache::opts::Opts;
use crate::domain::kernel::cachevalue::cache::update_fn::UpdateFn;
use crate::domain::kernel::cachevalue::cache::cache_cfg::CacheCfg;
use crate::domain::kernel::cachevalue::cache::cache::Cache;

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// New allocates a new cached value instance. Tt must be initialized with
/// `.TnitOnce`.
pub fn new<T: Clone + Send + Sync + 'static>() -> Arc<Cache<T>> {
    Arc::new(Cache {
        limits: parking_lot::RwLock::new(CacheCfg {
            update_fn: None,
            async_update_fn: None,
            ttl: Duration::ZERO,
            opts: Opts::default(),
        }),
        once: std::sync::Once::new(),
        val: ArcSwapOption::empty(),
        last_update_ms: AtomicI64::new(0),
        updating: parking_lot::Mutex::new(()),
        updating_async: tokio::sync::Mutex::new(()),
        bg_updating: AtomicBool::new(false),
    })
}

/// NewFromFunc allocates a new cached value instance and initializes it with an
/// update function, making it ready for use.
pub fn new_from_func<T: Clone + Send + Sync + 'static>(ttl: Duration, options: Opts, update: UpdateFn<T>) -> Arc<Cache<T>> {
    Arc::new(Cache {
        limits: parking_lot::RwLock::new(CacheCfg {
            update_fn: Some(update),
            async_update_fn: None,
            ttl,
            opts: options,
        }),
        once: std::sync::Once::new(),
        val: ArcSwapOption::empty(),
        last_update_ms: AtomicI64::new(0),
        updating: parking_lot::Mutex::new(()),
        updating_async: tokio::sync::Mutex::new(()),
        bg_updating: AtomicBool::new(false),
    })
}
