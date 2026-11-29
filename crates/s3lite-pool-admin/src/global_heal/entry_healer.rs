use crate::prelude::*;
use crate::*;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::pkg::{wildcard, workers};
use crate::global_heal::heal_in_pool::HealInPool;
use crate::global_heal::result_sink::ResultSink;
use crate::global_heal::lifecycle_scheduler::LifecycleScheduler;
use crate::global_heal::version_outcome::VersionOutcome;

#[cfg(test)]
#[path = "entry_healer_tests.rs"]
mod tests;

// Heals the entries of a bucket listing; cloned into every task that heals an entry.
#[derive(Clone)]
pub struct EntryHealer {
    pub(super) deps: Arc<ObjectLayerDeps>,
    pub(super) ctx: Ctx,
    pub(super) tracker: Arc<SharedHealingTracker>,
    pub(super) sequence: Arc<HealSequence>,
    pub(super) sink: ResultSink,
    pub(super) heal_in_pool: HealInPool,
    pub(super) scheduler: LifecycleScheduler,
    pub(super) workers: Arc<workers::Workers>,
    // Versions uploaded after the drive healing started are not healed.
    pub(super) started: Timestamp,
}

impl EntryHealer {
fn heal_options() -> admin_types::HealOpts {
        admin_types::HealOpts {
            scan_mode: admin_types::HEAL_NORMAL_SCAN,
            remove: HEAL_DELETE_DANGLING,
            ..Default::default()
        }
    }

// Heals the entry on its own task and gives the worker ticket back when it is done.
    pub(super) async fn heal(self, bucket: String, mut entry: MetaCacheEntry) {
        let _give = scopeguard::guard(self.workers.clone(), |workers| workers.give()); // defer jt.Give()
        self.heal_entry(&bucket, &mut entry).await;
    }

// We might land at .metacache, .trash, .multipart: no need to heal them, only when bucket is the meta bucket.
    fn is_scratch_entry(&self, bucket: &str, name: &str) -> bool {
        bucket == self.deps.sys.meta()
            && ["buckets/*/.metacache/*", "tmp/.trash/*", "multipart/*"].iter().any(|pattern| wildcard::match_(pattern, name))
    }

// Directories (entry.name's with `/` suffix) and the scratch entries of the meta bucket are not healed.
    fn is_ignored(&self, bucket: &str, entry: &MetaCacheEntry) -> bool {
        entry.is_dir() || self.is_scratch_entry(bucket, &entry.name)
    }

async fn heal_entry(&self, bucket: &str, entry: &mut MetaCacheEntry) {
        if self.is_ignored(bucket, entry) {
            return;
        }

        // erasureObjects layer needs object names to be encoded
        let encoded_name = encode_dir_object(&entry.name);

        let Ok(file_infos) = entry.all_file_info_versions(bucket) else {
            self.heal_unreadable_entry(bucket, &entry.name, &encoded_name).await;
            return;
        };

        // All versions resulted in 'ObjectNotFound/VersionNotFound'
        match self.heal_versions(bucket, &encoded_name, &file_infos.versions).await {
            Some(version_not_found) if version_not_found == file_infos.versions.len() => return,
            Some(_) => {}
            None => return,
        }

        self.sink.send(HealEntryResult::done(entry.name.clone())).await;

        // Wait and proceed if there are active requests
        wait_for_low_http_req(self.deps.app).await;
    }

// Heals the versions of an entry; how many of them were not found, or None once the healing is canceled.
    async fn heal_versions(&self, bucket: &str, encoded_name: &str, versions: &[FileInfo]) -> Option<usize> {
        let mut version_not_found = 0;
        for version in versions {
            match self.heal_version(bucket, encoded_name, version).await {
                VersionOutcome::Reported => {}
                VersionOutcome::NotFound => version_not_found += 1,
                VersionOutcome::Canceled => return None,
            }
        }
        Some(version_not_found)
    }

// An entry whose versions cannot be read is healed as a whole, without a version id.
    async fn heal_unreadable_entry(&self, bucket: &str, name: &str, encoded_name: &str) {
        let healed = (self.heal_in_pool)(self.ctx.clone(), bucket.to_string(), encoded_name.to_string(), String::new(), Self::heal_options()).await;
        let result = match healed {
            Err(error) => {
                if is_err_object_not_found(&error) || is_err_version_not_found(&error) {
                    // queueing happens across namespace, ignore
                    // objects that are not found.
                    return;
                }
                self.sequence.count_failed(admin_types::HEAL_ITEM_OBJECT);
                healing_log_if(&self.ctx, &anyhow!("unable to heal object {bucket}/{name}: {error}"), &[]);
                HealEntryResult::failure(0)
            }
            Ok(healed) => {
                self.sequence.count_healed(admin_types::HEAL_ITEM_OBJECT);
                HealEntryResult::success(healed.object_size as u64)
            }
        };

        self.sink.send(result).await;
    }

async fn heal_version(&self, bucket: &str, encoded_name: &str, version: &FileInfo) -> VersionOutcome {
        // Ignore healing a version that is uploaded after the drive
        // healing started.
        if !self.started.is_zero() && version.mod_time > self.started {
            return if self.sink.send(HealEntryResult::skipped(version.size as u64)).await { VersionOutcome::NotFound } else { VersionOutcome::Canceled };
        }
        self.scheduler.schedule(bucket, &version.name, version).await;

        let healed = (self.heal_in_pool)(self.ctx.clone(), bucket.to_string(), encoded_name.to_string(), version.version_id.clone(), Self::heal_options()).await;
        let failure = match healed {
            Err(error) if is_err_object_not_found(&error) || is_err_version_not_found(&error) => {
                // queueing happens across namespace, ignore
                // objects that are not found.
                return VersionOutcome::NotFound;
            }
            Err(error) => Some(error),
            Ok(healed) => self.unexpected_state(&healed),
        };

        let result = self.version_result(bucket, version, failure);
        if self.sink.send(result).await { VersionOutcome::Reported } else { VersionOutcome::Canceled }
    }

// Counts the healed or failed version, logs a failure, and makes the result to report.
    fn version_result(&self, bucket: &str, version: &FileInfo, failure: Option<Error>) -> HealEntryResult {
        let size = version.size as u64;
        let Some(error) = failure else {
            self.sequence.count_healed(admin_types::HEAL_ITEM_OBJECT);
            return HealEntryResult::success(size);
        };
        self.sequence.count_failed(admin_types::HEAL_ITEM_OBJECT);
        let version_label = if version.version_id.is_empty() { String::new() } else { format!(" (version-id={})", version.version_id) };
        healing_log_if(&self.ctx, &anyhow!("unable to heal object {}/{}{}: {}", bucket, version.name, version_label, error), &[]);
        HealEntryResult::failure(size)
    }

// Look for the healing results: the drive that is healed has to be in the ok state afterwards.
    fn unexpected_state(&self, healed: &admin_types::HealResultItem) -> Option<Error> {
        let state = &healed.after.drives[self.tracker.disk_index() as usize].state;
        (*state != admin_types::DRIVE_STATE_OK).then(|| anyhow!("unexpected after heal state: {state}"))
    }
}
