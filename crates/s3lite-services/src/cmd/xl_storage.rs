//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.
pub use s3lite_xl_storage::cmd::xl_storage::*;

// ---- the data scanner of a drive (engine hook) ----
//
// `xlStorage::NSScanner` belongs to the drive crate (s3lite-xl-storage): it keeps the "scanning" count and forwards here
// through `XlStorageHost::ns_scanner` (`RootXlStorageHost`). The scan needs the lifecycle, replication,
// object-lock and versioning services of the server and the data scanner's vocabulary, so it lives in the root crate.
use crate::prelude::*;
use crate::internal::bucket::lifecycle;
use crate::internal::config::storageclass;
use crate::internal::ioutil as xioutil;
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_xl_storage::host::NsScanRequest;
use std::sync::atomic::{AtomicBool, Ordering};
use super::*;

pub(crate) async fn xl_storage_ns_scanner(app: &'static AppState, s: &Arc<XlStorage>, ctx: &Ctx, request: NsScanRequest) -> Result<DataUsageCache> {
    let svc = ScannerService::of(app);
    let NsScanRequest { cache, updates, scan_mode, we_sleep } = request;
    let mut cache = cache;

    let stop_fn = svc.scanner.scanner_metrics.log(svc.app, ScannerMetricScanBucketDrive, &[&s.drive_path, &cache.info.name]);
    // defer func() { res := ...; stopFn(res) }()
    // NOTE: err is reported through `finish` below on every return path.
    let finish = |err: Option<&Error>| {
        let mut res: HashMap<String, String> = HashMap::new();
        if let Some(e) = err {
            res.insert("err".to_string(), e.to_string());
        }
        stop_fn(res);
    };

    // Updates must be closed before we return.
    // defer xioutil.SafeClose(updates) -- the sender is moved into cache.Info.updates below / dropped on return.

    // Check if the current bucket has a configured lifecycle policy
    if let Ok(l) = app.ilm.lifecycle_sys.get_value(&cache.info.name).await {
        let l = Arc::new(l);
        if l.has_active_rules("") {
            cache.info.life_cycle = Some(l);
        }
    }

    // Check if the current bucket has replication configuration
    if let Ok((r, _)) = app.buckets.bucket_metadata_sys.get_replication_config(ctx, &cache.info.name).await
        && r.has_active_rules("", true)
        && let Ok(tgts) = app.repl.bucket_target_sys.list_bucket_targets(ctx, &cache.info.name) {
            cache.info.replication = ReplicationConfig {
                config: Some((*r).clone()),
                remotes: Some(tgts),
            };
        }

    // Check if bucket is object locked.
    let lr = match app.buckets.bucket_object_lock_sys.get_value(&cache.info.name).await {
        Ok(lr) => lr,
        Err(e) => {
            scanner_log_once_if(ctx, Some(&e), &cache.info.name, &[]);
            finish(Some(&e));
            return Err(e);
        }
    };

    let vcfg = app.buckets.bucket_versioning_sys.get_value(&cache.info.name).await.ok();

    // return initialized object layer
    let obj_api = app.infra.object_layer();
    // object layer not initialized, return.
    let Some(obj_api) = obj_api else {
        finish(Some(&Error::from(PeerError::ServerNotInitialized)));
        return Err(PeerError::ServerNotInitialized.into());
    };

    let (pool_idx, set_idx, _) = s.get_disk_loc();

    let disks = match obj_api.get_disks(pool_idx as i32, set_idx as i32) {
        Ok(d) => d,
        Err(e) => {
            finish(Some(&e));
            return Err(e);
        }
    };

    cache.info.updates = updates.clone();

    let sc = s.clone();
    let ctxc = ctx.clone();
    let obj_ap_ic = obj_api.clone();
    let get_size: GetSizeFn = Arc::new(move |mut item: ScannerItem| -> Result<SizeSummary> {
        let s = &sc;
        let ctx = &ctxc;
        let obj_api = obj_ap_ic.clone();
        // Look for `xl.meta/xl.json' at the leaf.
        if !item.path.ends_with(&(SLASH_SEPARATOR.to_string() + XL_STORAGE_FORMAT_FILE)) &&
            !item.path.ends_with(&(SLASH_SEPARATOR.to_string() + XL_STORAGE_FORMAT_FILE_V1)) {
            // if no xl.meta/xl.json found, skip the file.
            return Err(StorageError::SkipFile.into());
        }
        let stop_fn = svc.scanner.scanner_metrics.log(svc.app, ScannerMetricScanObject, &[&s.drive_path, &path_join(&[&item.bucket, &item.object_path()])]);
        let res: HashMap<String, String> = HashMap::with_capacity(8);
        // defer func() { stopFn(res) }()
        let res = std::cell::RefCell::new(res);
        let _defer = scopeguard::guard((), |_| {
            stop_fn(res.borrow().clone());
        });

        let done_sz = svc.scanner.scanner_metrics.time_size(ScannerMetricReadMetadata);
        let reader = s3lite_rt::block_on(s.read_metadata(ctx, &item.path));
        let (buffer, rerr) = match reader {
            Ok(b) => (b, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        done_sz(buffer.len() as i32);
        res.borrow_mut().insert("metasize".to_string(), (buffer.len() as i64).to_string());
        if let Some(err) = rerr {
            res.borrow_mut().insert("err".to_string(), err.to_string());
            return Err(StorageError::SkipFile.into());
        }

        // Remove filename which is the meta file.
        item.transform_meta_dir();

        let fivs = get_file_info_versions(&buffer, &item.bucket, &item.object_path(), false);
        meta_data_pool_put(buffer);
        let fivs = match fivs {
            Ok(f) => f,
            Err(err) => {
                res.borrow_mut().insert("err".to_string(), err.to_string());
                return Err(StorageError::SkipFile.into());
            }
        };

        let versioned = vcfg.as_ref().is_some_and(|v| v.versioned(&item.object_path()));
        let mut obj_infos: Vec<ObjectInfo> = Vec::with_capacity(fivs.versions.len());
        for (_i, file_info) in fivs.versions.iter().enumerate() {
            obj_infos.push(file_info.to_object_info(&svc.app.cfg, &item.bucket, &item.object_path(), versioned));
        }
        let mut size_s = SizeSummary::default();
        for tier in app.tiers.tier_config_mgr.list_tiers() {
            if size_s.tiers.is_empty() {
                size_s.tiers = HashMap::new();
            }
            size_s.tiers.insert(tier.name, TierStats::default());
        }
        if !size_s.tiers.is_empty() {
            size_s.tiers.insert(storageclass::STANDARD.to_string(), TierStats::default());
            size_s.tiers.insert(storageclass::RRS.to_string(), TierStats::default());
        }

        // (Go checks `err != nil` here again; err is nil at this point.)

        let obj_present = Arc::new(AtomicBool::new(false));
        let obj_present_c = obj_present.clone();
        s3lite_rt::block_on(item.apply_actions(svc, ctx, obj_api, obj_infos, lr.clone(), &mut size_s, Some(Arc::new(move |oi: ObjectInfo, size: i64, actual_sz: i64, size_s: &mut SizeSummary| {
            obj_present_c.store(true, Ordering::SeqCst);
            if oi.delete_marker {
                size_s.delete_markers += 1;
            }
            if !oi.version_id.is_empty() && size == actual_sz {
                size_s.versions += 1;
            }
            size_s.total_size += size;

            // Skip tier accounting if object version is a delete-marker or a free-version
            // tracking deleted transitioned objects
            if oi.delete_marker || oi.transitioned_object.free_version {
                return;
            }
            let mut tier = oi.storage_class.clone();
            if tier.is_empty() {
                tier = storageclass::STANDARD.to_string(); // no SC means "STANDARD"
            }
            if oi.transitioned_object.status == lifecycle::TRANSITION_COMPLETE {
                tier = oi.transitioned_object.tier.clone();
            }
            if !size_s.tiers.is_empty()
                && let Some(state) = size_s.tiers.get(&tier).cloned() {
                    size_s.tiers.insert(tier, state.add(oi.tier_stats()));
                }
        }))));

        // apply tier sweep action on free versions
        for free_ver in fivs.free_versions.iter() {
            let oi = free_ver.to_object_info(&svc.app.cfg, &item.bucket, &item.object_path(), versioned);
            let done = svc.scanner.scanner_metrics.time(ScannerMetricTierObjSweep);
            if let Some(es) = app.ilm.expiry_state.read().as_ref() {
                es.enqueue_free_version(oi);
            }
            done();
        }

        // These are rather expensive. Skip if nobody listens.
        if app.tele.trace.num_subscribers(admin_types::TRACE_SCANNER) > 0 {
            let mut res = res.borrow_mut();
            if !fivs.free_versions.is_empty() {
                res.insert("free-versions".to_string(), (fivs.free_versions.len() as i64).to_string());
            }

            if size_s.versions > 0 {
                res.insert("versions".to_string(), size_s.versions.to_string());
            }
            res.insert("size".to_string(), size_s.total_size.to_string());
            for (name, tier) in size_s.tiers.iter() {
                res.insert(format!("tier-size-{name}"), tier.total_size.to_string());
                res.insert(format!("tier-versions-{name}"), tier.num_versions.to_string());
            }
            if size_s.failed_count > 0 {
                res.insert("repl-failed".to_string(), format!("{} versions, {} bytes", size_s.failed_count, size_s.failed_size));
            }
            if size_s.pending_count > 0 {
                res.insert("repl-pending".to_string(), format!("{} versions, {} bytes", size_s.pending_count, size_s.pending_size));
            }
            for (tgt, state) in size_s.repl_target_stats.iter() {
                res.insert(format!("repl-size-{tgt}"), state.replicated_size.to_string());
                res.insert(format!("repl-count-{tgt}"), state.replicated_count.to_string());
                if state.failed_count > 0 {
                    res.insert(format!("repl-failed-{tgt}"), format!("{} versions, {} bytes", state.failed_count, state.failed_size));
                }
                if state.pending_count > 0 {
                    res.insert(format!("repl-pending-{tgt}"), format!("{} versions, {} bytes", state.pending_count, state.pending_size));
                }
            }
        }
        if !obj_present.load(Ordering::SeqCst) {
            // we return StorageError::IgnoreFileContrib to signal this function's
            // callers to skip this object's contribution towards
            // usage.
            return Err(StorageError::IgnoreFileContrib.into());
        }
        Ok(size_s)
    });
    let (mut data_usage_info, derr) = scan_data_folder(svc, ctx, disks, s.clone(), cache, get_size, scan_mode, we_sleep).await;
    // defer xioutil.SafeClose(updates)
    xioutil::safe_close(updates);
    // Go closes the channel for every holder at once. A Rust channel closes when the last Sender is dropped, and
    // cache.Info.updates (set above, kept by the cache that scanDataFolder returns) is a clone: left in place it
    // keeps the channel open, the caller's updates collector (erasureObjects.nsScanner) never sees the end of the
    // stream and the scanner stalls for good after its first bucket.
    data_usage_info.info.updates = None;
    if let Err(e) = derr {
        finish(Some(&e));
        return Err(e);
    }

    data_usage_info.info.last_update = Timestamp::now();
    finish(None);
    Ok(data_usage_info)
}
