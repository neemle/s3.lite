use crate::prelude::*;
use crate::*;
use std::sync::Arc;
use crate::cmd::BG_HEALING_UUID;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::domain::kernel::units;
use crate::internal::color;
use crate::pkg::{console, workers};
use rand::seq::SliceRandom;
use std::ops::ControlFlow;
use tokio::sync::mpsc;
use crate::global_heal::heal_status::heal_in_pool;
use crate::global_heal::heal_in_pool::HealInPool;
use crate::global_heal::result_sink::ResultSink;
use crate::global_heal::bucket_rules::BucketRules;
use crate::global_heal::lifecycle_scheduler::LifecycleScheduler;
use crate::global_heal::entry_healer::EntryHealer;
use crate::global_heal::heal_dispatcher::HealDispatcher;

#[cfg(test)]
#[path = "set_healer_tests.rs"]
mod tests;

// The healing of the objects of one drive of an erasure set, bucket by bucket.
pub struct SetHealer<'set> {
    pub(super) erasure_objects: &'set ErasureObjects,
    pub(super) ctx: &'set Ctx,
    pub(super) tracker: Arc<SharedHealingTracker>,
    pub(super) sequence: Arc<HealSequence>,
    pub(super) object_layer: Arc<dyn ObjectLayer>,
    pub(super) heal_in_pool: HealInPool,
    pub(super) sink: ResultSink,
    // The error the caller gets to retry this drive for the buckets that failed healing or listing.
    pub(super) retry_error: Arc<parking_lot::Mutex<Option<Error>>>,
    pub(super) started: Timestamp,
}

impl<'set> SetHealer<'set> {
pub(super) fn new(erasure_objects: &'set ErasureObjects, ctx: &'set Ctx, tracker: Arc<SharedHealingTracker>, results: mpsc::Sender<HealEntryResult>) -> Result<Self> {
        let Some(sequence) = erasure_objects.deps.heal.background_heal_state().get_heal_sequence_by_token(BG_HEALING_UUID).0 else {
            return Err(anyhow!("no local healing sequence initialized, unable to heal the drive"));
        };
        let Some(object_layer) = erasure_objects.deps.app.infra.object_layer() else {
            return Err(PeerError::ServerNotInitialized.into());
        };

        let mut started = tracker.started();
        if started.is_zero() || started == *TIME_SENTINEL {
            healing_log_if(ctx, &anyhow!("unexpected tracker healing start time found: {started:?}"), &[]);
            started = Timestamp::default();
        }

        Ok(SetHealer {
            erasure_objects,
            ctx,
            tracker,
            heal_in_pool: heal_in_pool(erasure_objects, &object_layer),
            object_layer,
            sink: ResultSink { ctx: ctx.clone(), results, sequence: sequence.clone() },
            sequence,
            retry_error: Arc::new(parking_lot::Mutex::new(None)),
            started,
        })
    }

// Heals the buckets themselves, and works out how many objects are healed in parallel.
    pub(super) async fn prepare(&self, buckets: &[String]) -> Result<Arc<workers::Workers>> {
        for bucket in buckets {
            if let Err(error) = self.sequence.heal_bucket(self.object_layer.clone(), bucket, true).await {
                // Log bucket healing error if any, we shall retry again.
                healing_log_if(self.ctx, &error, &[]);
            }
        }

        let info = match self.tracker.disk().unwrap().disk_info(self.ctx, DiskInfoOptions::default()).await {
            Ok(info) => info,
            Err(error) => return Err(anyhow!("unable to get disk information before healing it: {error}")),
        };

        let num_cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get) as u64;
        let mut num_healers = (info.nr_requests.min(num_cores) / 4).max(4);
        // allow overriding this value as well..
        let configured = self.erasure_objects.deps.heal.heal_config.read().get_workers();
        if configured > 0 {
            num_healers = configured as u64;
        }

        healing_log_event(self.ctx, &format!("Healing drive '{}' - use {} parallel workers.", self.tracker.disk().unwrap().string(), num_healers), &[]);

        Ok(Arc::new(workers::sized(num_healers as usize)))
    }

// Heals all buckets with all objects
    pub(super) async fn heal_buckets(&self, buckets: &[String], workers: &Arc<workers::Workers>) -> Result<()> {
        for bucket in buckets {
            if self.tracker.is_healed(bucket) {
                continue;
            }
            if let ControlFlow::Break(outcome) = self.heal_bucket_objects(bucket, workers).await {
                return outcome;
            }
        }
        if let Some(error) = self.retry_error.lock().take() {
            return Err(error);
        }

        // Last sanity check
        let queued_buckets = self.tracker.queued_buckets();
        if !queued_buckets.is_empty() {
            return Err(anyhow!("not all buckets were healed: {queued_buckets:?}"));
        }

        Ok(())
    }

// Break ends the healing of the drive with the outcome, Continue goes on with the next bucket.
    async fn heal_bucket_objects(&self, bucket: &str, workers: &Arc<workers::Workers>) -> ControlFlow<Result<()>> {
        let forward_to = self.begin_bucket(bucket);

        let Some(rules) = self.rules_of_healed_bucket(bucket).await else {
            return ControlFlow::Continue(());
        };

        if *SERVER_DEBUG_LOG {
            console::debugf(&(color::green("healDrive:") + &format!(" healing bucket {} content on {} erasure set\n",
                bucket, units::ordinal((self.erasure_objects.set_index + 1) as i64))));
        }

        let disks = self.drives_to_list().await?;
        let listing = self.listing_options(self.dispatcher(bucket, rules, workers), forward_to, disks);
        let listed = list_path_raw(self.ctx, listing).await;
        workers.wait().await; // synchronize all the concurrent heal jobs
        self.finish_bucket(bucket, listed).await
    }

// Heals the bucket again in case if it is failed in the beginning of erasure set healing, and loads its rules;
    // None if either fails.
    async fn rules_of_healed_bucket(&self, bucket: &str) -> Option<Arc<BucketRules>> {
        if let Err(error) = self.sequence.heal_bucket(self.object_layer.clone(), bucket, true).await {
            self.retry_later(error);
            return None;
        }
        match BucketRules::load(self.erasure_objects, self.ctx, bucket).await {
            Ok(rules) => Some(Arc::new(rules)),
            Err(error) => {
                self.retry_later(error);
                None
            }
        }
    }

// Marks the bucket as healed, unless its listing failed or the healing was canceled.
    async fn finish_bucket(&self, bucket: &str, listed: Result<()>) -> ControlFlow<Result<()>> {
        if let Err(error) = listed {
            // Set this such that when we return this function
            // we let the caller retry this disk again for the
            // buckets it failed to list.
            *self.retry_error.lock() = Some(error);
        }

        if let Some(error) = self.retry_error.lock().as_ref() {
            healing_log_if(self.ctx, &anyhow!("listing failed with: {error} on bucket: {bucket}"), &[]);
            return ControlFlow::Continue(());
        }

        // If context is canceled don't mark as done...
        if let Some(error) = self.ctx.err() {
            return ControlFlow::Break(Err(error.into()));
        }
        self.tracker.bucket_done(bucket);
        healing_log_if(self.ctx, self.tracker.update(self.ctx).await.err().as_ref(), &[]);
        ControlFlow::Continue(())
    }

// Moves the tracker to the bucket; returns the object to forward the listing to.
    fn begin_bucket(&self, bucket: &str) -> String {
        // If we resume to the same bucket, forward to last known item.
        let current_bucket = self.tracker.get_bucket();
        let forward_to = if current_bucket == bucket { self.tracker.get_object() } else { String::new() };
        if !current_bucket.is_empty() {
            // Reset to where last bucket ended if resuming.
            self.tracker.resume();
        }
        self.tracker.set_object("");
        self.tracker.set_bucket(bucket);
        forward_to
    }

// Set this such that when we return from healing the drive
    // we let the caller retry this disk again for the
    // buckets that failed healing.
    fn retry_later(&self, error: Error) {
        healing_log_if(self.ctx, &error, &[]);
        *self.retry_error.lock() = Some(error);
    }

// The drives of the set that serve the listing: the ones that are not healing themselves.
    async fn drives_to_list(&self) -> ControlFlow<Result<()>, Vec<Option<Arc<dyn StorageAPI>>>> {
        let (mut disks, _, healing) = self.erasure_objects.get_online_disks_with_healing_and_info(true).await;
        let healing = healing as usize;
        if disks.len() == healing {
            // All drives in this erasure set were reformatted for some reasons, abort healing and mark it as successful
            healing_log_if(self.ctx, &anyhow!("all drives are in healing state, aborting.."), &[]);
            return ControlFlow::Break(Ok(()));
        }

        disks.truncate(disks.len() - healing); // healing drives are always at the end of the list

        if disks.len() < self.erasure_objects.set_drive_count / 2 {
            return ControlFlow::Break(Err(anyhow!("not enough drives (found={}, healing={}, total={}) are available to heal `{}`", disks.len(), healing, self.erasure_objects.set_drive_count, self.tracker.disk().unwrap().string())));
        }

        disks.shuffle(&mut rand::rng());
        ControlFlow::Continue(disks)
    }

fn dispatcher(&self, bucket: &str, rules: Arc<BucketRules>, workers: &Arc<workers::Workers>) -> HealDispatcher {
        let deps = self.erasure_objects.deps.clone();
        HealDispatcher {
            healer: EntryHealer {
                scheduler: LifecycleScheduler { deps: deps.clone(), ctx: self.ctx.clone(), rules, object_layer: self.object_layer.clone() },
                deps,
                ctx: self.ctx.clone(),
                tracker: self.tracker.clone(),
                sequence: self.sequence.clone(),
                sink: self.sink.clone(),
                heal_in_pool: self.heal_in_pool.clone(),
                workers: workers.clone(),
                started: self.started,
            },
            bucket: bucket.to_string(),
        }
    }

fn listing_options(&self, dispatcher: HealDispatcher, forward_to: String, disks: Vec<Option<Arc<dyn StorageAPI>>>) -> ListPathRawOptions {
        let disk_count = disks.len();
        let retry_error = self.retry_error.clone();
        let agreed_dispatcher = dispatcher.clone();
        ListPathRawOptions {
            disks,
            bucket: dispatcher.bucket.clone(),
            recursive: true,
            forward_to,
            min_disks: 1,
            report_not_found: false,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| agreed_dispatcher.dispatch(entry))),
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _: &[Option<Error>]| {
                let entry = dispatcher.resolve_partial(entries);
                dispatcher.dispatch(entry)
            })),
            finished: Some(Box::new(move |errors: &[Option<Error>]| {
                let success = count_errs(errors, None);
                if success < disk_count / 2 + 1 {
                    *retry_error.lock() = Some(anyhow!("one or more errors reported during listing: {}", errors.iter().flatten().map(ToString::to_string).collect::<Vec<_>>().join("\n")));
                }
            })),
            ..Default::default()
        }
    }
}
