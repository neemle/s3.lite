//! PORT OF go-src/internal/cachevalue/cache.go (156 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use arc_swap::ArcSwapOption;

/// Opts contains options for the cache.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    /// When set to true, return the last cached value
    /// even if updating the value errors out.
    /// Returns the last good value AND the error.
    pub ReturnLastGood: bool,

    /// If NoWait is set, Get() will return the last good value,
    /// if TTL has expired but 2x TTL has not yet passed,
    /// but will fetch a new value in the background.
    pub NoWait: bool,
}

/// updateFn must return an updated value.
/// (context.Context argument dropped)
pub type UpdateFn<T> = Arc<dyn Fn() -> Result<T> + Send + Sync>;

struct CacheCfg<T> {
    /// updateFn must return an updated value.
    /// If an error is returned the cached value is not set.
    /// Only one caller will call this function at any time, others will be blocking.
    /// The returned value can no longer be modified once returned.
    /// Should be set before calling Get().
    updateFn: Option<UpdateFn<T>>,

    /// ttl for a cached value.
    ttl: Duration,

    opts: Opts,
}

/// Cache contains a synchronized value that is considered valid
/// for a specific amount of time.
/// An Update function must be set to provide an updated value when needed.
pub struct Cache<T> {
    cfg: parking_lot::RwLock<CacheCfg<T>>,

    /// Once can be used to initialize values for lazy initialization.
    /// Should be set before calling Get().
    pub Once: std::sync::Once,

    // Managed values.
    val: ArcSwapOption<T>,
    lastUpdateMs: AtomicI64,
    updating: parking_lot::Mutex<()>,
    // Rust helper for the Go `updating.TryLock()` + goroutine-held-lock trick.
    bgUpdating: AtomicBool,
}

fn nowMs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// New allocates a new cached value instance. Tt must be initialized with
/// `.TnitOnce`.
pub fn New<T: Clone + Send + Sync + 'static>() -> Arc<Cache<T>> {
    Arc::new(Cache {
        cfg: parking_lot::RwLock::new(CacheCfg { updateFn: None, ttl: Duration::ZERO, opts: Opts::default() }),
        Once: std::sync::Once::new(),
        val: ArcSwapOption::empty(),
        lastUpdateMs: AtomicI64::new(0),
        updating: parking_lot::Mutex::new(()),
        bgUpdating: AtomicBool::new(false),
    })
}

/// NewFromFunc allocates a new cached value instance and initializes it with an
/// update function, making it ready for use.
pub fn NewFromFunc<T: Clone + Send + Sync + 'static>(ttl: Duration, opts: Opts, update: UpdateFn<T>) -> Arc<Cache<T>> {
    Arc::new(Cache {
        cfg: parking_lot::RwLock::new(CacheCfg { updateFn: Some(update), ttl, opts }),
        Once: std::sync::Once::new(),
        val: ArcSwapOption::empty(),
        lastUpdateMs: AtomicI64::new(0),
        updating: parking_lot::Mutex::new(()),
        bgUpdating: AtomicBool::new(false),
    })
}

impl<T: Clone + Send + Sync + 'static> Cache<T> {
    /// InitOnce initializes the cache with a TTL and an update function. It is
    /// guaranteed to be called only once.
    pub fn InitOnce(&self, ttl: Duration, opts: Opts, update: UpdateFn<T>) {
        self.Once.call_once(|| {
            let mut cfg = self.cfg.write();
            cfg.ttl = ttl;
            cfg.updateFn = Some(update);
            cfg.opts = opts;
        });
    }

    /// GetWithCtx will return a cached value or fetch a new one.
    /// passes a caller context, if caller context cancels nothing
    /// is cached.
    /// If the Update function returns an error the value is forwarded as is and not cached.
    // TODO(port): ctx dropped (use CancellationToken if cancellation matters)
    pub fn GetWithCtx(self: &Arc<Self>) -> Result<T> {
        let t = self;
        let mut v = t.val.load_full();
        let (ttl, opts) = {
            let cfg = t.cfg.read();
            (cfg.ttl, cfg.opts)
        };
        let vTime = t.lastUpdateMs.load(Ordering::SeqCst);
        let tNow = nowMs();
        if let Some(v) = &v {
            if tNow - vTime < ttl.as_millis() as i64 {
                return Ok((**v).clone());
            }
        }

        // Fetch new value asynchronously, while we do not return an error
        // if v != nil value or
        if opts.NoWait && v.is_some() && tNow - vTime < (ttl.as_millis() as i64) * 2 {
            // TryLock + goroutine: approximated with an atomic flag + thread that takes the lock.
            if t.bgUpdating.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                let t2 = Arc::clone(t);
                std::thread::spawn(move || {
                    let _g = t2.updating.lock();
                    let _ = t2.update();
                    t2.bgUpdating.store(false, Ordering::SeqCst);
                });
            }
            return Ok((**v.as_ref().unwrap()).clone());
        }

        // Get lock. Either we get it or we wait for it.
        let _guard = t.updating.lock();

        let since = nowMs() - t.lastUpdateMs.load(Ordering::SeqCst);
        if since < ttl.as_millis() as i64 {
            // There is a new value, release lock and return it.
            v = t.val.load_full();
            if let Some(v) = v {
                return Ok((*v).clone());
            }
        }

        t.update()?;

        Ok((*t.val.load_full().unwrap()).clone())
    }

    /// Get will return a cached value or fetch a new one.
    /// Tf the Update function returns an error the value is forwarded as is and not cached.
    pub fn Get(self: &Arc<Self>) -> Result<T> {
        self.GetWithCtx()
    }

    pub fn update(&self) -> Result<()> {
        let t = self;
        let (updateFn, opts) = {
            let cfg = t.cfg.read();
            (cfg.updateFn.clone(), cfg.opts)
        };
        let updateFn = updateFn.expect("cachevalue: updateFn not set");
        let val = match updateFn() {
            Ok(v) => v,
            Err(err) => {
                if opts.ReturnLastGood && t.val.load().is_some() {
                    // Keep last good value, so update
                    // does not return an error.
                    return Ok(());
                }
                return Err(err);
            }
        };

        t.val.store(Some(Arc::new(val)));
        t.lastUpdateMs.store(nowMs(), Ordering::SeqCst);
        Ok(())
    }
}
