//! The dynamic sleeper: sleeps a multiple of the time an action took, so a background job yields to the foreground load; the factor
//! can be changed while a job sleeps.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

pub struct DynamicSleeper {
    pub mu: parking_lot::RwLock<DynamicSleeperInner>,

    // isScanner should be set when this is used by the scanner
    // to record metrics.
    pub is_scanner: bool,
}

pub struct DynamicSleeperInner {
    // Sleep factor
    pub factor: f64,

    // maximum sleep cap,
    // set to <= 0 to disable.
    pub max_sleep: Duration,

    // Don't sleep at all, if time taken is below this value.
    // This is to avoid too small costly sleeps.
    pub min_sleep: Duration,

    // cycle will be closed
    pub cycle: Arc<tokio::sync::Notify>,
}

// newDynamicSleeper
pub fn new_dynamic_sleeper(factor: f64, max_wait: Duration, is_scanner: bool) -> Arc<DynamicSleeper> {
    Arc::new(DynamicSleeper {
        mu: parking_lot::RwLock::new(DynamicSleeperInner {
            factor: factor,
            cycle: Arc::new(tokio::sync::Notify::new()),
            max_sleep: max_wait,
            min_sleep: Duration::from_micros(100),
        }),
        is_scanner: is_scanner,
    })
}

/// The func returned by `dynamicSleeper.Timer`: awaiting it sleeps for the time elapsed since the timer started.
/// Resolves to the time it yielded (`None` when the sleep was cut short or too small to sleep).
pub type SleeperWait = futures::future::BoxFuture<'static, Option<Duration>>;

impl DynamicSleeper {
    // Timer returns a timer that has started.
    // When the returned future is awaited it will wait (Go: calling the returned func).
    pub fn timer(self: &Arc<Self>, ctx: &Ctx) -> SleeperWait {
        let start = std::time::Instant::now();
        let sleeper = self.clone();
        let ctx = ctx.clone();
        Box::pin(async move {
            let done_at = std::time::Instant::now();
            sleeper.sleep(&ctx, done_at.duration_since(start)).await
        })
    }

    // Sleep sleeps the specified time multiplied by the sleep factor.
    // If the factor is updated the sleep will be done again with the new factor.
    // Returns the time slept when the full time elapsed (what the scanner counts as yielded), None otherwise.
    pub async fn sleep(&self, ctx: &Ctx, base: Duration) -> Option<Duration> {
        loop {
            // Grab current values
            let (min_wait, max_wait, factor, cycle) = {
                let guard = self.mu.read();
                (guard.min_sleep, guard.max_sleep, guard.factor, guard.cycle.clone())
            };
            // Don't sleep for really small amount of time
            let mut want_sleep = Duration::from_nanos((base.as_nanos() as f64 * factor) as u64);
            if want_sleep <= min_wait {
                return None;
            }
            if !max_wait.is_zero() && want_sleep > max_wait {
                want_sleep = max_wait;
            }
            if let Some(slept) = Self::wait_for(ctx, want_sleep, &cycle).await {
                return slept;
            }
        }
    }

    /// Sleeps for the time. Returns the outcome of `sleep`, or none when the factor was updated before the time elapsed.
    pub async fn wait_for(ctx: &Ctx, want_sleep: Duration, cycle: &tokio::sync::Notify) -> Option<Option<Duration>> {
        let timer = tokio::time::sleep(want_sleep);
        tokio::pin!(timer);
        let notified = cycle.notified();
        tokio::select! {
            _ = ctx.cancelled() => Some(timer.is_elapsed().then_some(want_sleep)),
            _ = &mut timer => Some(Some(want_sleep)),
            // We expired, or the sleep has to be done again with the new factor.
            _ = notified => timer.is_elapsed().then_some(Some(want_sleep)),
        }
    }

    // Update the current settings and cycle all waiting.
    // Parameters are the same as in the constructor.
    pub fn update(&self, factor: f64, max_wait: Duration) {
        let mut guard = self.mu.write();
        if (guard.factor - factor).abs() < 1e-10 && guard.max_sleep == max_wait {
            return;
        }
        // Update values and cycle waiting.
        guard.cycle.notify_waiters(); // xioutil.SafeClose(d.cycle)
        guard.factor = factor;
        guard.max_sleep = max_wait;
        guard.cycle = Arc::new(tokio::sync::Notify::new());
    }
}
