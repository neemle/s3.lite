use crate::prelude::*;
use crate::*;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use crate::global_heal::heal_status::collect_results;
use crate::global_heal::set_healer::SetHealer;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsGlobalHeal1 {
    // healErasureSet lists and heals all objects in a specific erasure set
    async fn heal_erasure_set(&self, ctx: &Ctx, buckets: &[String], tracker: Arc<SharedHealingTracker>) -> Result<()>;
}

impl ErasureObjectsGlobalHeal1 for ErasureObjects {
    // healErasureSet lists and heals all objects in a specific erasure set
    async fn heal_erasure_set(&self, ctx: &Ctx, buckets: &[String], tracker: Arc<SharedHealingTracker>) -> Result<()> {
        // Results channel / collector
        let (results, results_receiver) = mpsc::channel::<HealEntryResult>(1000);
        let healer = SetHealer::new(self, ctx, tracker.clone(), results)?;

        let (outcome, collector) = match healer.prepare(buckets).await {
            Ok(workers) => {
                // Collect updates to tracker from concurrent healEntry calls
                let collector = tokio::spawn(collect_results(tracker.clone(), ctx.clone(), results_receiver));
                (healer.heal_buckets(buckets, &workers).await, Some(collector))
            }
            Err(error) => (Err(error), None),
        };

        // defer func() { close(results); <-quitting }()
        drop(healer);
        if let Some(collector) = collector {
            let _ = collector.await;
        }

        // Final tracer update before quitting
        tracker.set_object("");
        tracker.set_bucket("");
        healing_log_if(ctx, tracker.update(ctx).await.err().as_ref(), &[]);

        outcome
    }
}
