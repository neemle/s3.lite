//! Fan-out of one call over a set of targets, each on its own task, with the per-target errors kept next to the outputs.
#![warn(unused_must_use)]
use crate::pkg::sync::errgroup;
use anyhow::{Error, Result};
use std::sync::Arc;

/// Runs `call` on every target that is present, each on its own task (`concurrency` caps how many run at once, 0 means
/// no cap), and returns what the calls produced next to their errors. An absent target fails with `offline` and leaves
/// the default output.
pub async fn fan_out_to<Target, Output, Call, Pending>(targets: &[Option<Target>], offline: fn() -> Error, concurrency: usize, call: Call) -> (Vec<Output>, Vec<Option<Error>>)
where
    Target: Clone,
    Output: Default + Send + 'static,
    Call: Fn(Target) -> Pending,
    Pending: std::future::Future<Output = Result<Output>> + Send + 'static,
{
    fan_out_all(targets, concurrency, |target| {
        let pending = target.clone().map(&call);
        async move { pending.ok_or_else(offline)?.await }
    })
    .await
}

/// Runs `call` on every target, each on its own task (`concurrency` caps how many run at once, 0 means no cap), and returns what
/// the calls produced next to their errors.
pub async fn fan_out_all<Target, Output, Call, Pending>(targets: &[Target], concurrency: usize, call: Call) -> (Vec<Output>, Vec<Option<Error>>)
where
    Output: Default + Send + 'static,
    Call: Fn(&Target) -> Pending,
    Pending: std::future::Future<Output = Result<Output>> + Send + 'static,
{
    let group = errgroup::with_n_errs(targets.len()).with_concurrency(concurrency);
    let outputs: Arc<parking_lot::Mutex<Vec<Output>>> = Arc::new(parking_lot::Mutex::new((0..targets.len()).map(|_| Output::default()).collect()));
    for (index, target) in targets.iter().enumerate() {
        let pending = call(target);
        let outputs = outputs.clone();
        group.spawn(async move {
            let output = pending.await?;
            outputs.lock()[index] = output;
            Ok(())
        }, index);
    }
    let errs = group.wait().await;
    let outputs = std::mem::take(&mut *outputs.lock());
    (outputs, errs)
}

#[cfg(test)]
#[path = "fan_out_tests.rs"]
mod tests;
