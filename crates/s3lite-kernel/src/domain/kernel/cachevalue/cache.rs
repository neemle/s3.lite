//! PORT OF go-src/internal/cachevalue/cache.go (156 lines)
#![warn(unused_must_use)]
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;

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

/// updateFn must return an updated value.
/// (context.Context argument dropped)
pub type UpdateFn<T> = Arc<dyn Fn() -> Result<T> + Send + Sync>;

/// AsyncUpdateFn is the async flavour of updateFn: used by caches that are read from async code, so that the
/// refresh is awaited instead of being driven through a blocking bridge.
pub type AsyncUpdateFn<T> = Arc<dyn Fn() -> futures::future::BoxFuture<'static, Result<T>> + Send + Sync>;

struct CacheCfg<T> {
    /// updateFn must return an updated value.
    /// If an error is returned the cached value is not set.
    /// Only one caller will call this function at any time, others will be blocking.
    /// The returned value can no longer be modified once returned.
    /// Should be set before calling Get().
    update_fn: Option<UpdateFn<T>>,

    /// asyncUpdateFn, when set (InitOnceAsync), is used by GetAsync; the sync Get falls back to blocking on it.
    async_update_fn: Option<AsyncUpdateFn<T>>,

    /// ttl for a cached value.
    ttl: Duration,

    opts: Opts,
}

/// Cache contains a synchronized value that is considered valid
/// for a specific amount of time.
/// An Update function must be set to provide an updated value when needed.
pub struct Cache<T> {
    limits: parking_lot::RwLock<CacheCfg<T>>,

    /// Once can be used to initialize values for lazy initialization.
    /// Should be set before calling Get().
    pub once: std::sync::Once,

    // Managed values.
    val: ArcSwapOption<T>,
    last_update_ms: AtomicI64,
    updating: parking_lot::Mutex<()>,
    // Async counterpart of `updating`, held across awaits by GetAsync.
    updating_async: tokio::sync::Mutex<()>,
    // Rust helper for the Go `updating.TryLock()` + goroutine-held-lock trick.
    bg_updating: AtomicBool,
}

/// FastRead - how the cached value can be served without taking the update lock.
enum FastRead<T> {
    /// Within ttl.
    Fresh(T),
    /// Past ttl but within 2x ttl and NoWait is set: serve it and refresh in the background.
    Stale(T),
    /// Nothing usable cached.
    Miss,
}

fn now_ms() -> i64 {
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

impl<T: Clone + Send + Sync + 'static> Cache<T> {
    /// InitOnce initializes the cache with a TTL and an update function. It is
    /// guaranteed to be called only once.
    pub fn init_once(&self, ttl: Duration, options: Opts, update: UpdateFn<T>) {
        self.once.call_once(|| {
            let mut config = self.limits.write();
            config.ttl = ttl;
            config.update_fn = Some(update);
            config.opts = options;
        });
    }

    /// InitOnceAsync is InitOnce with an async update function; read the cache with GetAsync.
    pub fn init_once_async(&self, ttl: Duration, options: Opts, update: AsyncUpdateFn<T>) {
        self.once.call_once(|| {
            let mut config = self.limits.write();
            config.ttl = ttl;
            config.async_update_fn = Some(update);
            config.opts = options;
        });
    }

    /// GetAsync is GetWithCtx for caches initialised with InitOnceAsync: the refresh is awaited (and the
    /// NoWait background refresh runs as a tokio task) instead of blocking the calling thread.
    pub async fn get_async(self: &Arc<Self>) -> Result<T> {
        let cache = self;
        let (fast, ttl_ms) = cache.fast_read();
        match fast {
            FastRead::Fresh(value) => return Ok(value),
            FastRead::Stale(value) => {
                cache.refresh_in_background_async();
                return Ok(value);
            }
            FastRead::Miss => {}
        }

        let _guard = cache.updating_async.lock().await;
        if let Some(value) = cache.value_within(ttl_ms) {
            return Ok(value);
        }

        cache.update_async().await?;

        Ok((*cache.val.load_full().unwrap()).clone())
    }

    /// fast_read - classifies the cached value: fresh (within ttl), stale but servable while a background
    /// refresh runs (NoWait, within 2x ttl) or a miss. Also returns the ttl in milliseconds.
    fn fast_read(&self) -> (FastRead<T>, i64) {
        let value = self.val.load_full();
        let (ttl, options) = {
            let config = self.limits.read();
            (config.ttl, config.opts)
        };
        let ttl_ms = ttl.as_millis() as i64;
        let age = now_ms() - self.last_update_ms.load(Ordering::SeqCst);
        let fast = match value {
            Some(value) if age < ttl_ms => FastRead::Fresh((*value).clone()),
            Some(value) if options.no_wait && age < ttl_ms * 2 => FastRead::Stale((*value).clone()),
            _ => FastRead::Miss,
        };
        (fast, ttl_ms)
    }

    /// value_within - the cached value when it was refreshed less than `ttlMs` ago (e.g. by another caller
    /// while we waited for the update lock).
    fn value_within(&self, ttl_ms: i64) -> Option<T> {
        let since = now_ms() - self.last_update_ms.load(Ordering::SeqCst);
        if since >= ttl_ms {
            return None;
        }
        self.val.load_full().map(|value| (*value).clone())
    }

    /// refresh_in_background_async - starts one background refresh task unless one is already running.
    fn refresh_in_background_async(self: &Arc<Self>) {
        if self
            .bg_updating
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let t2 = Arc::clone(self);
        tokio::spawn(async move {
            let _g = t2.updating_async.lock().await;
            let _ = t2.update_async().await;
            t2.bg_updating.store(false, Ordering::SeqCst);
        });
    }

    /// refresh_in_background - starts one background refresh thread unless one is already running.
    fn refresh_in_background(self: &Arc<Self>) {
        // TryLock + goroutine: approximated with an atomic flag + thread that takes the lock.
        if self
            .bg_updating
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let t2 = Arc::clone(self);
        std::thread::spawn(move || {
            let _g = t2.updating.lock();
            let _ = t2.update();
            t2.bg_updating.store(false, Ordering::SeqCst);
        });
    }

    async fn update_async(&self) -> Result<()> {
        let (update_fn, options) = {
            let config = self.limits.read();
            (config.async_update_fn.clone(), config.opts)
        };
        let update_fn = update_fn.expect("cachevalue: asyncUpdateFn not set");
        let value = match update_fn().await {
            Ok(value) => value,
            Err(error) => {
                if options.return_last_good && self.val.load().is_some() {
                    return Ok(());
                }
                return Err(error);
            }
        };
        self.val.store(Some(Arc::new(value)));
        self.last_update_ms.store(now_ms(), Ordering::SeqCst);
        Ok(())
    }

    /// GetWithCtx will return a cached value or fetch a new one.
    /// passes a caller context, if caller context cancels nothing
    /// is cached.
    /// If the Update function returns an error the value is forwarded as is and not cached.
    // TODO(port): ctx dropped (use CancellationToken if cancellation matters)
    pub fn get_with_ctx(self: &Arc<Self>) -> Result<T> {
        let cache = self;
        // Fetch new value asynchronously, while we do not return an error
        // if v != nil value or
        let (fast, ttl_ms) = cache.fast_read();
        match fast {
            FastRead::Fresh(value) => return Ok(value),
            FastRead::Stale(value) => {
                cache.refresh_in_background();
                return Ok(value);
            }
            FastRead::Miss => {}
        }

        // Get lock. Either we get it or we wait for it.
        let _guard = cache.updating.lock();

        // There may be a new value, release lock and return it.
        if let Some(value) = cache.value_within(ttl_ms) {
            return Ok(value);
        }

        cache.update()?;

        Ok((*cache.val.load_full().unwrap()).clone())
    }

    /// Get will return a cached value or fetch a new one.
    /// Tf the Update function returns an error the value is forwarded as is and not cached.
    pub fn get_value(self: &Arc<Self>) -> Result<T> {
        self.get_with_ctx()
    }

    pub fn update(&self) -> Result<()> {
        let cache = self;
        let (update_fn, async_update_fn, options) = {
            let config = cache.limits.read();
            (config.update_fn.clone(), config.async_update_fn.clone(), config.opts)
        };
        // A cache initialised with InitOnceAsync read through the sync API: drive the async update to completion.
        let updated = match (update_fn, async_update_fn) {
            (Some(f), _) => f(),
            (None, Some(af)) => s3lite_rt::block_on(af()),
            (None, None) => panic!("cachevalue: updateFn not set"),
        };
        let value = match updated {
            Ok(value) => value,
            Err(error) => {
                if options.return_last_good && cache.val.load().is_some() {
                    // Keep last good value, so update
                    // does not return an error.
                    return Ok(());
                }
                return Err(error);
            }
        };

        cache.val.store(Some(Arc::new(value)));
        cache.last_update_ms.store(now_ms(), Ordering::SeqCst);
        Ok(())
    }
}
