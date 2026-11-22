//! Items lowered out of `cmd/data_scanner/part_06_impl_dynamic_sleeper` so that the crates form a DAG (services split, phase A).

use crate::cmd::RuntimeState;
use std::sync::Arc;
use crate::cmd::AuditLogOptions;
use std::time::Duration;
use crate::cmd::DynamicSleeper;
use anyhow::Error;
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::audit_log_internal;
use s3lite_ctx::Ctx;

/// The func returned by `dynamicSleeper.Timer`: awaiting it sleeps for the time elapsed since the timer started.
/// Resolves to the time it yielded (`None` when the sleep was cut short or too small to sleep).
pub(crate) type SleeperWait = futures::future::BoxFuture<'static, Option<Duration>>;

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
    pub(crate) async fn wait_for(ctx: &Ctx, want_sleep: Duration, cycle: &tokio::sync::Notify) -> Option<Option<Duration>> {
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

// ILMExpiry - audit trail for ILM expiry
pub(crate) const ILM_EXPIRY: &str = "ilm:expiry";

// ILMFreeVersionDelete - audit trail for ILM free-version delete
pub(crate) const ILM_FREE_VERSION_DELETE: &str = "ilm:free-version-delete";

// ILMTransition - audit trail for ILM transitioning.
pub(crate) const ILM_TRANSITION: &str = " ilm:transition";

pub(crate) fn audit_log_lifecycle(runtime: &RuntimeState, ctx: &Ctx, oi: ObjectInfo, (event, tags): (&str, HashMap<String, String>), trace_fn: Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync>) {
    let mut api_name = String::new();
    match event {
        ILM_EXPIRY => {
            api_name = "ILMExpiry".to_string();
        }
        ILM_FREE_VERSION_DELETE => {
            api_name = "ILMFreeVersionDelete".to_string();
        }
        ILM_TRANSITION => {
            api_name = "ILMTransition".to_string();
        }
        _ => {}
    }
    audit_log_internal(
        runtime,
        &ctx.clone(),
        AuditLogOptions {
            event: event.to_string(),
            api_name: api_name,
            bucket: oi.bucket.clone(),
            object: oi.name.clone(),
            version_id: oi.version_id,
            tags: tags.clone(),
            ..Default::default()
        },
    );
    trace_fn(event, Some(tags), None);
}
