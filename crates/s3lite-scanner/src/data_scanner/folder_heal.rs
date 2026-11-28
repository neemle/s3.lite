use crate::cmd::StorageAPI;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    HealSource, SleeperWait, scanner_log_if,
};
use s3lite_types::cmd::{
    FileInfo, is_err_object_not_found,
    is_err_version_not_found,
};
use std::collections::HashMap;
use anyhow::{Error, Result, anyhow};
use crate::cmd::ScannerMetric::{
    ScannerMetricHealAbandonedObject,
    ScannerMetricHealAbandonedVersion,
};
use std::sync::atomic::{AtomicBool, Ordering};
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::{
    ListPathRawOptions, MetaCacheEntries, MetaCacheEntry,
};
use crate::data_scanner::abandoned_healer::AbandonedHealer;

#[cfg(test)]
#[path = "folder_heal_tests.rs"]
mod folder_heal_tests;

/// The heal of one abandoned folder: the callbacks of the raw listing of it.
#[derive(Clone)]
pub(super) struct FolderHeal {
    pub(super) healer: Arc<AbandonedHealer>,
    pub(super) bucket: String,
    pub(super) ctx: Ctx,
    pub(super) found: Arc<AtomicBool>,
}

impl FolderHeal {
pub(super) fn options(&self, disks: &[Arc<dyn StorageAPI>], prefix: String) -> ListPathRawOptions {
        let (agreed, partial, finished) = (self.clone(), self.clone(), self.clone());
        ListPathRawOptions {
            disks: disks.iter().cloned().map(Some).collect(),
            bucket: self.bucket.clone(),
            path: prefix,
            recursive: true,
            report_not_found: true,
            min_disks: self.healer.quorum,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| -> futures::future::BoxFuture<'static, ()> { agreed.on_agreed(&entry) })),
            // Some disks have data for this.
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _errs: &[Option<Error>]| -> futures::future::BoxFuture<'static, ()> { partial.on_partial(entries) })),
            // Too many disks failed.
            finished: Some(Box::new(move |errs: &[Option<Error>]| finished.on_finished(errs))),
            ..Default::default()
        }
    }

fn on_agreed(&self, entry: &MetaCacheEntry) -> futures::future::BoxFuture<'static, ()> {
        (self.healer.update_current_path)(&entry.name);
        self.healer.debug(format_args!("{} got agreement: {}\n", self.healer.log_prefix, entry.name));
        Box::pin(std::future::ready(()))
    }

fn on_finished(&self, errs: &[Option<Error>]) {
        self.healer.debug(format_args!("{} too many errors: {errs:?}\n", self.healer.log_prefix));
        self.ctx.cancel();
    }

fn on_partial(&self, entries: &mut MetaCacheEntries) -> futures::future::BoxFuture<'static, ()> {
        if !(self.healer.should_heal)() {
            self.ctx.cancel();
            return Box::pin(std::future::ready(()));
        }
        let Some(entry) = self.resolve(entries) else {
            return Box::pin(std::future::ready(()));
        };
        let mut wait: SleeperWait = Box::pin(async { None });
        if (self.healer.we_sleep)() {
            // wait timer per object.
            wait = self.healer.svc.timer(&self.ctx);
        }
        let heal = self.clone();
        Box::pin(async move { heal.heal_entry(entry, wait).await })
    }

fn resolve(&self, entries: &mut MetaCacheEntries) -> Option<MetaCacheEntry> {
        match entries.resolve(&mut self.healer.resolver.lock()) {
            (Some(entry), _) => Some(entry),
            // check if we can get one entry at least
            // proceed to heal nonetheless, since
            // this object might be dangling.
            _ => entries.first_found().0.cloned(),
        }
    }

async fn heal_entry(&self, mut entry: MetaCacheEntry, wait: SleeperWait) {
        let svc = self.healer.svc;
        // defer wait()
        (self.healer.update_current_path)(&entry.name);
        let stop_fn = svc.log_metric(ScannerMetricHealAbandonedObject, &[&self.healer.root, &entry.name]);
        let mut custom: HashMap<String, String> = HashMap::new();
        self.heal_versions(&mut entry, &mut custom).await;
        stop_fn(custom);
        wait.await;
    }

async fn heal_versions(&self, entry: &mut MetaCacheEntry, custom: &mut HashMap<String, String>) {
        self.healer.debug(format_args!("{} resolved to: {}, dir: {}\n", self.healer.log_prefix, entry.name, entry.is_dir()));
        if entry.is_dir() {
            return;
        }
        // We got an entry which we should be able to heal.
        let Ok(versions) = entry.all_file_info_versions(&self.bucket) else {
            self.heal_unreadable(&entry.name).await;
            return;
        };
        custom.insert("versions".to_string(), versions.versions.len().to_string());
        let (mut success_versions, mut fail_versions) = (0, 0);
        for version in versions.versions.iter() {
            if self.heal_version(&versions.name, version).await {
                success_versions += 1;
            } else {
                fail_versions += 1;
            }
        }
        custom.insert("success_versions".to_string(), success_versions.to_string());
        custom.insert("failed_versions".to_string(), fail_versions.to_string());
    }

async fn queue_object(&self, object: &str, version_id: &str) -> Result<()> {
        let source = HealSource { bucket: self.bucket.clone(), object: object.to_string(), version_id: version_id.to_string(), ..Default::default() };
        self.healer.sequence.queue_heal_task(source, admin_types::HEAL_ITEM_OBJECT).await
    }

fn note_outcome(&self, outcome: &Result<()>) {
        self.found.store(self.found.load(Ordering::SeqCst) || outcome.is_ok(), Ordering::SeqCst);
    }

/// Heals an object whose versions cannot be read from the entry.
    async fn heal_unreadable(&self, object: &str) {
        let outcome = self.queue_object(object, "").await;
        if let Err(error) = &outcome
            && !is_err_object_not_found(error)
            && !is_err_version_not_found(error)
        {
            scanner_log_if(&self.ctx, &error, &[]);
        }
        self.note_outcome(&outcome);
    }

/// Heals one version of an object. Returns whether it succeeded.
    async fn heal_version(&self, object: &str, version: &FileInfo) -> bool {
        let stop_fn = self.healer.svc.scanner.scanner_metrics.time_size(ScannerMetricHealAbandonedVersion);
        let outcome = self.queue_object(object, &version.version_id).await;
        stop_fn(version.size as i32);
        if let Err(error) = &outcome
            && !is_err_object_not_found(error)
            && !is_err_version_not_found(error)
        {
            scanner_log_if(&self.ctx, anyhow!("{}, Object {}/{}/{}", error, self.bucket, object, version.version_id), &[]);
        }
        self.note_outcome(&outcome);
        outcome.is_ok()
    }
}
