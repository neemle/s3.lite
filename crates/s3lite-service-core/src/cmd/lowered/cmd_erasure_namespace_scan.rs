//! Items lowered out of `cmd/erasure/namespace_scan` so that the crates form a DAG (services split, phase A).

use rand::seq::SliceRandom;
use rand::RngExt;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::NSScannerOpts;
use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use s3lite_types::cmd::BucketInfo;
use crate::cmd::DATA_USAGE_CACHE_NAME;
use s3lite_types::reloc::usage_cache::DATA_USAGE_ROOT;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::usage_cache::DataUsageCacheInfo;
use s3lite_types::reloc::usage_cache::DataUsageEntry;
use s3lite_types::reloc::usage_cache::DataUsageEntryInfo;
use std::time::Duration;
use crate::cmd::ErasureObjects;
use std::collections::HashMap;
use anyhow::Result;
use crate::cmd::scanner_log_if;
use crate::cmd::scanner_log_once_if;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;

/// The cycle a namespace scan belongs to and how deep it heals.
#[derive(Clone, Copy)]
pub struct ScanCycle {
    pub want_cycle: u32,
    pub heal_scan_mode: admin_types::HealScanMode,
}

pub type BucketQueue = Arc<tokio::sync::Mutex<mpsc::Receiver<BucketInfo>>>;

/// One namespace scan of an erasure set: the buckets go through a shuffled work queue, one scanner per usable drive takes
/// buckets from it, and a saver owns the data usage cache of the set.
pub struct NamespaceScan {
    pub set: ErasureObjects,
    pub ctx: Ctx,
    pub cycle: ScanCycle,
    pub skip_healing: bool,
}

impl NamespaceScan {
    pub fn new(set: ErasureObjects, ctx: Ctx, cycle: ScanCycle, skip_healing: bool) -> Self {
        Self { set, ctx, cycle, skip_healing }
    }

    pub async fn run(self, buckets: Vec<BucketInfo>, mut disks: Vec<Option<Arc<dyn StorageAPI>>>, updates: mpsc::Sender<DataUsageCache>) -> Result<()> {
        // Load bucket totals
        let mut previous = DataUsageCache::default();
        previous.load(&self.ctx.to_token(), self.set.shared_object_io(), DATA_USAGE_CACHE_NAME).await?;

        // New cache..
        let mut cache = DataUsageCache {
            info: DataUsageCacheInfo {
                name: DATA_USAGE_ROOT.to_string(),
                next_cycle: previous.info.next_cycle,
                ..Default::default()
            },
            cache: HashMap::with_capacity(previous.cache.len()),
            ..Default::default()
        };
        let queue = Self::queue_buckets(&buckets, &previous, &mut cache).await;

        let (results_sender, results_receiver) = mpsc::channel::<DataUsageEntryInfo>(disks.len());
        let saver = tokio::spawn(CacheSaver { ctx: self.ctx.clone(), set: self.set.clone(), want_cycle: self.cycle.want_cycle, updates }.run(cache, results_receiver));

        // Restrict parallelism for disk usage scanner
        // upto GOMAXPROCS if GOMAXPROCS is < len(disks)
        let max_procs = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        disks.truncate(max_procs);

        // Start one scanner per disk
        let scanners: Vec<_> = disks
            .into_iter()
            .flatten()
            .map(|disk| tokio::spawn(self.disk_scanner(disk, queue.clone(), results_sender.clone()).run()))
            .collect();
        for scanner in scanners {
            let _ = scanner.await;
        }
        drop(results_sender); // xioutil.SafeClose(bucketResults)
        let _ = saver.await;

        Ok(())
    }

    /// Puts all buckets into a queue, new buckets first. The buckets are shuffled so that different erasure sets scan them in a
    /// different order: otherwise the same set of buckets would be scanned at any given point in time, and the wider spread is
    /// needed when there are lots of buckets with different order of objects in them. Known buckets carry their totals into `cache`.
    pub async fn queue_buckets(buckets: &[BucketInfo], previous: &DataUsageCache, cache: &mut DataUsageCache) -> BucketQueue {
        let (queue_sender, queue_receiver) = mpsc::channel::<BucketInfo>(buckets.len());
        let mut shuffled: Vec<&BucketInfo> = buckets.iter().collect();
        shuffled.shuffle(&mut rand::rng());
        for bucket in shuffled.iter().filter(|bucket| previous.find(&bucket.name).is_none()) {
            let _ = queue_sender.send((*bucket).clone()).await; // Go ignores the returned error
        }
        for bucket in &shuffled {
            if let Some(known) = previous.find(&bucket.name) {
                cache.replace(&bucket.name, DATA_USAGE_ROOT, known.clone());
                let _ = queue_sender.send((*bucket).clone()).await; // Go ignores the returned error
            }
        }
        Arc::new(tokio::sync::Mutex::new(queue_receiver))
    }

    pub fn disk_scanner(&self, disk: Arc<dyn StorageAPI>, queue: BucketQueue, results: mpsc::Sender<DataUsageEntryInfo>) -> DiskScanner {
        DiskScanner { ctx: self.ctx.clone(), set: self.set.clone(), cycle: self.cycle, skip_healing: self.skip_healing, disk, queue, results }
    }
}

/// Owns the data usage cache of a set while the disk scanners deliver the usage of their buckets.
pub struct CacheSaver {
    pub ctx: Ctx,
    pub set: ErasureObjects,
    pub want_cycle: u32,
    pub updates: mpsc::Sender<DataUsageCache>,
}

impl CacheSaver {
    pub async fn run(self, mut cache: DataUsageCache, mut results: mpsc::Receiver<DataUsageEntryInfo>) {
        // Add jitter to the update time so multiple sets don't sync up.
        let period = Duration::from_nanos(self.set.deps.scanner.cache_save_period.load(Ordering::SeqCst) as u64);
        let update_time = period + period.mul_f64(rand::rng().random::<f64>() / 3.0);
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + update_time, update_time);
        let mut last_save: Option<Timestamp> = None;

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if Some(cache.info.last_update) != last_save {
                        self.save_and_publish(&cache, "nsscanner-cache-update").await;
                        last_save = Some(cache.info.last_update);
                    }
                }
                entry = results.recv() => match entry {
                    Some(entry) => {
                        cache.replace(&entry.name, &entry.parent, entry.entry);
                        cache.info.last_update = Timestamp::now();
                    }
                    None => {
                        // Save final state...
                        cache.info.next_cycle = self.want_cycle;
                        cache.info.last_update = Timestamp::now();
                        self.save_and_publish(&cache, "nsscanner-channel-closed").await;
                        return;
                    }
                }
            }
        }
    }

    pub async fn save_and_publish(&self, cache: &DataUsageCache, log_id: &str) {
        let saves = &self.set.deps.scanner.max_concurrent_scanner_saves;
        scanner_log_once_if(&self.ctx, cache.save(saves, &self.ctx.to_token(), self.set.shared_object_io(), DATA_USAGE_CACHE_NAME).await.err().as_ref(), log_id, &[]);
        let _ = self.updates.send(cache.clone()).await; // Go ignores the returned error
    }
}

/// Scans the buckets taken from the shared queue on one drive.
pub struct DiskScanner {
    pub ctx: Ctx,
    pub set: ErasureObjects,
    pub cycle: ScanCycle,
    pub skip_healing: bool,
    pub disk: Arc<dyn StorageAPI>,
    pub queue: BucketQueue,
    pub results: mpsc::Sender<DataUsageEntryInfo>,
}

impl DiskScanner {
    pub async fn run(self) {
        loop {
            let Some(bucket) = self.queue.lock().await.recv().await else {
                return;
            };
            if self.ctx.err().is_some() || !self.scan_bucket(&bucket).await {
                return;
            }
        }
    }

    /// Scans one bucket and reports its usage; false when the scan was cancelled.
    pub async fn scan_bucket(&self, bucket: &BucketInfo) -> bool {
        let cache_name = path_join(&[&bucket.name, DATA_USAGE_CACHE_NAME]);
        let mut cache = self.load_bucket_cache(bucket, &cache_name).await;

        // Collect updates.
        let (updates_sender, updates_receiver) = mpsc::channel::<DataUsageEntry>(1);
        let collector = self.forward_updates(cache.info.name.clone(), updates_receiver);
        // Calc usage
        let options = NSScannerOpts { updates: Some(updates_sender), scan_mode: self.cycle.heal_scan_mode, should_sleep: Box::new(|| false) };
        let scanned = self.disk.ns_scanner(&self.ctx, cache.clone(), options).await;
        // This ensures that we don't close the results channel while the updates collector still holds a reference to it.
        let _ = collector.await;
        match scanned {
            Ok(scanned) => cache = scanned,
            Err(error) => {
                scanner_log_if(&self.ctx, Some(&error), &[]);
                return true;
            }
        }

        // Flatten for upstream, but save full state.
        let root = cache.root().map(|root| cache.flatten(root)).unwrap_or_default();
        let report = DataUsageEntryInfo { name: cache.info.name.clone(), parent: DATA_USAGE_ROOT.to_string(), entry: root };
        tokio::select! {
            _ = self.ctx.cancelled() => return false,
            _ = self.results.send(report) => {}
        }

        // Save cache
        let saves = &self.set.deps.scanner.max_concurrent_scanner_saves;
        scanner_log_if(&self.ctx, cache.save(saves, &self.ctx.to_token(), self.set.shared_object_io(), &cache_name).await.err().as_ref(), &[]);
        true
    }

    pub async fn load_bucket_cache(&self, bucket: &BucketInfo, cache_name: &str) -> DataUsageCache {
        let mut cache = DataUsageCache::default();
        scanner_log_if(&self.ctx, cache.load(&self.ctx.to_token(), self.set.shared_object_io(), cache_name).await.err().as_ref(), &[]);
        if cache.info.name.is_empty() {
            cache.info.name = bucket.name.clone();
        }
        cache.info.skip_healing = self.skip_healing;
        cache.info.next_cycle = self.cycle.want_cycle;
        if cache.info.name != bucket.name {
            cache.info = DataUsageCacheInfo { name: bucket.name.clone(), last_update: Timestamp::default(), next_cycle: self.cycle.want_cycle, ..Default::default() };
        }
        cache
    }

    /// Passes the partial usage of a bucket scan on to the saver.
    pub fn forward_updates(&self, name: String, mut updates: mpsc::Receiver<DataUsageEntry>) -> tokio::task::JoinHandle<()> {
        let ctx = self.ctx.clone();
        let results = self.results.clone();
        tokio::spawn(async move {
            while let Some(update) = updates.recv().await {
                let report = DataUsageEntryInfo { name: name.clone(), parent: DATA_USAGE_ROOT.to_string(), entry: update };
                tokio::select! {
                    _ = ctx.cancelled() => {}
                    _ = results.send(report) => {}
                }
            }
        })
    }
}
