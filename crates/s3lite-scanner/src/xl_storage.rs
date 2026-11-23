//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::anyhow;
use crate::data_usage_cache::DataUsageCacheIO;
use s3lite_config::internal::config::drive;
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketReplicationSources, BucketVersioningQueries, buckets, ilm, repl,
    tier, tiers,
};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, PoolDecommissionControl, RemoteTargetCatalog, ReplicationStatsReports,
    TierLookup,
};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use s3lite_xl_storage::cmd::xl_storage::XlStorage;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::ActionsAccountingFn;
use crate::cmd::AppState;
use crate::cmd::HostDecrypter;
use std::sync::Arc;
use crate::cmd::DataFolderScan;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::cmd::FileInfoVersions;
use crate::cmd::GetSizeFn;
use std::collections::HashMap;
use crate::cmd::ItemActions;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::domain::types::PeerError;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use crate::cmd::ScannerItem;
use crate::cmd::ScannerMetric::ScannerMetricReadMetadata;
use crate::cmd::ScannerMetric::ScannerMetricScanBucketDrive;
use crate::cmd::ScannerMetric::ScannerMetricScanObject;
use crate::cmd::ScannerMetric::ScannerMetricTierObjSweep;
use crate::cmd::ScannerService;
use s3lite_types::reloc::usage_cache::SizeSummary;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::usage_cache::TierStats;
use s3lite_types::cmd::XL_STORAGE_FORMAT_FILE_V1;
use s3lite_types::cmd::get_file_info_versions;
use s3lite_types::cmd::meta_data_pool_put;
use crate::cmd::scanner_log_once_if;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_config::internal::config::storageclass;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_xl_storage::host::NsScanRequest;
use std::sync::atomic::{AtomicBool, Ordering};

/// Attaches the lifecycle configuration of the bucket to the scan cache when it has active rules.
async fn attach_lifecycle(ilm: &'static IlmState, cache: &mut DataUsageCache) {
    if let Ok(lifecycle_config) = ilm.lifecycle_sys().get_value(&cache.info.name).await {
        let lifecycle_config = Arc::new(lifecycle_config);
        if lifecycle_config.has_active_rules("") {
            cache.info.life_cycle = Some(lifecycle_config);
        }
    }
}

/// Attaches the replication configuration of the bucket to the scan cache when it has active rules.
async fn attach_replication(buckets: &'static BucketsState, repl: &'static ReplState, ctx: &Ctx, cache: &mut DataUsageCache) {
    let Ok((replication_config, _)) = buckets.bucket_metadata_sys.get_replication_config(ctx, &cache.info.name).await else { return };
    if !replication_config.has_active_rules("", true) {
        return;
    }
    if let Some(targets) = repl.bucket_target_sys.clone().and_then(|registry| registry.list_bucket_targets(ctx, &cache.info.name).ok()) {
        cache.info.replication = ReplicationConfig { config: Some((*replication_config).clone()), remotes: Some(targets) };
    }
}

/// The tier statistics every object of the scan starts with: one per configured tier and the storage classes.
fn new_size_summary(tiers: &TiersState) -> SizeSummary {
    let mut summary = SizeSummary::default();
    for tier in tiers.tier_config_mgr.list_tiers() {
        summary.tiers.insert(tier.name, TierStats::default());
    }
    if !summary.tiers.is_empty() {
        summary.tiers.insert(storageclass::STANDARD.to_string(), TierStats::default());
        summary.tiers.insert(storageclass::RRS.to_string(), TierStats::default());
    }
    summary
}

/// Counts one object version in the size summary.
fn account_version(summary: &mut SizeSummary, info: &ObjectInfo, size: i64, actual_size: i64) {
    if info.delete_marker {
        summary.delete_markers += 1;
    }
    if !info.version_id.is_empty() && size == actual_size {
        summary.versions += 1;
    }
    summary.total_size += size;

    // Skip tier accounting if object version is a delete-marker or a free-version
    // tracking deleted transitioned objects
    if info.delete_marker || info.transitioned_object.free_version {
        return;
    }
    let mut tier = info.storage_class.clone();
    if tier.is_empty() {
        tier = storageclass::STANDARD.to_string(); // no SC means "STANDARD"
    }
    if info.transitioned_object.status == lifecycle::TRANSITION_COMPLETE {
        tier = info.transitioned_object.tier.clone();
    }
    if let Some(stats) = summary.tiers.get(&tier).cloned() {
        summary.tiers.insert(tier, stats.add(info.tier_stats()));
    }
}

/// The numbers of the replication and tiers of an object that go to the scanner trace.
fn trace_summary(trace: &mut HashMap<String, String>, free_version_count: usize, summary: &SizeSummary) {
    if free_version_count > 0 {
        trace.insert("free-versions".to_string(), (free_version_count as i64).to_string());
    }
    if summary.versions > 0 {
        trace.insert("versions".to_string(), summary.versions.to_string());
    }
    trace.insert("size".to_string(), summary.total_size.to_string());
    for (name, tier) in summary.tiers.iter() {
        trace.insert(format!("tier-size-{name}"), tier.total_size.to_string());
        trace.insert(format!("tier-versions-{name}"), tier.num_versions.to_string());
    }
    if summary.failed_count > 0 {
        trace.insert("repl-failed".to_string(), format!("{} versions, {} bytes", summary.failed_count, summary.failed_size));
    }
    if summary.pending_count > 0 {
        trace.insert("repl-pending".to_string(), format!("{} versions, {} bytes", summary.pending_count, summary.pending_size));
    }
    for (target, state) in summary.repl_target_stats.iter() {
        trace.insert(format!("repl-size-{target}"), state.replicated_size.to_string());
        trace.insert(format!("repl-count-{target}"), state.replicated_count.to_string());
        if state.failed_count > 0 {
            trace.insert(format!("repl-failed-{target}"), format!("{} versions, {} bytes", state.failed_count, state.failed_size));
        }
        if state.pending_count > 0 {
            trace.insert(format!("repl-pending-{target}"), format!("{} versions, {} bytes", state.pending_count, state.pending_size));
        }
    }
}

/// What the scan of the objects of one bucket on one drive consults for every object.
struct ObjectScan {
    app: &'static AppState,
    svc: ScannerService,
    drive: Arc<XlStorage>,
    ctx: Ctx,
    versioning: Option<versioning::Versioning>,
    object_lock: objectlock::Retention,
    obj_api: Arc<dyn ObjectLayer>,
}

impl ObjectScan {
    /// Reads the versions of the object from its metadata file; the failures go to the trace.
    fn read_versions(&self, item: &mut ScannerItem, trace: &std::cell::RefCell<HashMap<String, String>>) -> Result<FileInfoVersions> {
        let done_reading = self.svc.scanner.scanner_metrics.time_size(ScannerMetricReadMetadata);
        let read = s3lite_rt::block_on(self.drive.read_metadata(&self.ctx, &item.path));
        let (buffer, read_error) = match read {
            Ok(buffer) => (buffer, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        done_reading(buffer.len() as i32);
        trace.borrow_mut().insert("metasize".to_string(), (buffer.len() as i64).to_string());
        if let Some(error) = read_error {
            trace.borrow_mut().insert("err".to_string(), error.to_string());
            return Err(StorageError::SkipFile.into());
        }

        // Remove filename which is the meta file.
        item.transform_meta_dir();

        let versions = get_file_info_versions(&buffer, &item.bucket, &item.object_path(), false);
        meta_data_pool_put(buffer);
        versions.map_err(|error| {
            trace.borrow_mut().insert("err".to_string(), error.to_string());
            StorageError::SkipFile.into()
        })
    }

    /// Frees the versions that track deleted transitioned objects.
    fn sweep_free_versions(&self, versions: &FileInfoVersions, item: &ScannerItem, versioned: bool) {
        for free_version in versions.free_versions.iter() {
            let object_info = free_version.to_object_info(&HostDecrypter(self.app.host_ports()), &item.bucket, &item.object_path(), versioned);
            let done = self.svc.scanner.scanner_metrics.time(ScannerMetricTierObjSweep);
            if let Some(expiry_state) = self.app.ilm.expiry_state_now() {
                expiry_state.enqueue_free_version(object_info);
            }
            done();
        }
    }

    /// The size summary of one object (the callback of the data scanner).
    fn size_of(&self, mut item: ScannerItem) -> Result<SizeSummary> {
        // Look for `xl.meta/xl.json' at the leaf.
        if !item.path.ends_with(&(SLASH_SEPARATOR.to_string() + XL_STORAGE_FORMAT_FILE)) && !item.path.ends_with(&(SLASH_SEPARATOR.to_string() + XL_STORAGE_FORMAT_FILE_V1)) {
            // if no xl.meta/xl.json found, skip the file.
            return Err(StorageError::SkipFile.into());
        }
        let stop_fn = self.svc.log_metric(ScannerMetricScanObject, &[&self.drive.drive_path, &path_join(&[&item.bucket, &item.object_path()])]);
        // defer func() { stopFn(res) }()
        let trace = std::cell::RefCell::new(HashMap::<String, String>::with_capacity(8));
        let _defer = scopeguard::guard((), |_| {
            stop_fn(trace.borrow().clone());
        });

        let versions = self.read_versions(&mut item, &trace)?;
        let versioned = self.versioning.as_ref().is_some_and(|versioning| versioning.versioned(&item.object_path()));
        let object_infos: Vec<ObjectInfo> = versions.versions.iter().map(|file_info| file_info.to_object_info(&HostDecrypter(self.app.host_ports()), &item.bucket, &item.object_path(), versioned)).collect();
        let mut summary = new_size_summary(&self.app.tiers);

        let object_present = Arc::new(AtomicBool::new(false));
        let present = object_present.clone();
        let accounting: ActionsAccountingFn = Arc::new(move |info: ObjectInfo, size: i64, actual_size: i64, summary: &mut SizeSummary| {
            present.store(true, Ordering::SeqCst);
            account_version(summary, &info, size, actual_size);
        });
        s3lite_rt::block_on(ItemActions { item: &item, svc: self.svc, ctx: &self.ctx, obj_api: self.obj_api.clone(), versions: object_infos, retention: self.object_lock.clone(), summary: &mut summary, accounting: Some(accounting) }.apply());

        // apply tier sweep action on free versions
        self.sweep_free_versions(&versions, &item, versioned);

        // These are rather expensive. Skip if nobody listens.
        if self.app.tele.trace.num_subscribers(admin_types::TRACE_SCANNER) > 0 {
            trace_summary(&mut trace.borrow_mut(), versions.free_versions.len(), &summary);
        }
        if !object_present.load(Ordering::SeqCst) {
            // we return StorageError::IgnoreFileContrib to signal this function's
            // callers to skip this object's contribution towards
            // usage.
            return Err(StorageError::IgnoreFileContrib.into());
        }
        Ok(summary)
    }
}

/// Scans the bucket of the cache on the drive, the objects of the drive are sized by the scanner callback.
async fn scan_bucket_on_drive(app: &'static AppState, drive: &Arc<XlStorage>, ctx: &Ctx, request: NsScanRequest) -> Result<DataUsageCache> {
    let svc = ScannerService::of(app);
    let NsScanRequest { mut cache, updates, scan_mode, we_sleep } = request;

    // return initialized object layer; object layer not initialized, return.
    let Some(obj_api) = app.infra.object_layer() else {
        return Err(PeerError::ServerNotInitialized.into());
    };

    // Updates must be closed before we return.
    // defer xioutil.SafeClose(updates) -- the sender is moved into cache.Info.updates below / dropped on return.

    // Check if the current bucket has a configured lifecycle policy
    attach_lifecycle(&app.ilm, &mut cache).await;
    // Check if the current bucket has replication configuration
    attach_replication(&app.buckets, &app.repl, ctx, &mut cache).await;

    // Check if bucket is object locked.
    let object_lock = app.buckets.bucket_object_lock_sys.get_value(&cache.info.name).await.inspect_err(|error| scanner_log_once_if(ctx, Some(error), &cache.info.name, &[]))?;
    let versioning = app.buckets.bucket_versioning_sys.get_value(&cache.info.name).await.ok();

    let (pool_index, set_index, _) = drive.get_disk_loc();
    let disks = obj_api.get_disks(pool_index as i32, set_index as i32)?;

    cache.info.updates = updates.clone();

    let object_scan = ObjectScan { app, svc, drive: drive.clone(), ctx: ctx.clone(), versioning, object_lock, obj_api };
    let get_size: GetSizeFn = Arc::new(move |item: ScannerItem| object_scan.size_of(item));
    let (mut data_usage_info, scan_error) = DataFolderScan { svc, disks, drive: drive.clone(), cache, get_size, scan_mode, we_sleep }.run(ctx).await;
    // defer xioutil.SafeClose(updates)
    xioutil::safe_close(updates);
    // Go closes the channel for every holder at once. A Rust channel closes when the last Sender is dropped, and
    // cache.Info.updates (set above, kept by the cache that scanDataFolder returns) is a clone: left in place it
    // keeps the channel open, the caller's updates collector (erasureObjects.nsScanner) never sees the end of the
    // stream and the scanner stalls for good after its first bucket.
    data_usage_info.info.updates = None;
    scan_error?;

    data_usage_info.info.last_update = Timestamp::now();
    Ok(data_usage_info)
}

pub async fn xl_storage_ns_scanner(app: &'static AppState, drive: &Arc<XlStorage>, ctx: &Ctx, request: NsScanRequest) -> Result<DataUsageCache> {
    let svc = ScannerService::of(app);
    let stop_fn = svc.log_metric(ScannerMetricScanBucketDrive, &[&drive.drive_path, &request.cache.info.name]);
    let result = scan_bucket_on_drive(app, drive, ctx, request).await;
    // defer func() { res := ...; stopFn(res) }()
    let mut report: HashMap<String, String> = HashMap::new();
    if let Err(error) = &result {
        report.insert("err".to_string(), error.to_string());
    }
    stop_fn(report);
    result
}
pub use s3lite_xl_storage::cmd::xl_storage::*;
