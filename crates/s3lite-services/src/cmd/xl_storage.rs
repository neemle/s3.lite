//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.
pub use s3lite_xl_storage::cmd::xl_storage::*;

// ---- the data scanner of a drive (engine hook) ----
//
// `xlStorage::NSScanner` belongs to the drive crate (s3lite-xl-storage): it keeps the "scanning" count and forwards here
// through `XlStorageHost::ns_scanner` (`RootXlStorageHost`). The scan needs the lifecycle, replication,
// object-lock and versioning services of the server and the data scanner's vocabulary, so it lives in the root crate.
use crate::prelude::*;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication;
use crate::internal::config::storageclass;
use crate::internal::ioutil as xioutil;
use crate::madmin;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_xl_storage::host::NsScanRequest;
use std::sync::atomic::{AtomicBool, Ordering};
use super::*;

pub async fn xlStorageNSScanner(s: &Arc<xlStorage>, ctx: &Ctx, req: NsScanRequest) -> Result<dataUsageCache> {
    xlStorageNSScannerWith(app(), s, ctx, req).await
}

pub async fn xlStorageNSScannerWith(app: &'static AppState, s: &Arc<xlStorage>, ctx: &Ctx, req: NsScanRequest) -> Result<dataUsageCache> {
    let svc = ScannerService::of(app);
    let NsScanRequest { cache, updates, scanMode, weSleep } = req;
    let mut cache = cache;

    let mut err: Option<Error> = None;
    let stopFn = svc.scanner.scanner_metrics.log(scannerMetricScanBucketDrive, &[&s.drivePath, &cache.Info.Name]);
    // defer func() { res := ...; stopFn(res) }()
    // NOTE: err is reported through `finish` below on every return path.
    let finish = |err: &Option<Error>| {
        let mut res: HashMap<String, String> = HashMap::new();
        if let Some(e) = err {
            res.insert("err".to_string(), e.to_string());
        }
        stopFn(res);
    };

    // Updates must be closed before we return.
    // defer xioutil.SafeClose(updates) -- the sender is moved into cache.Info.updates below / dropped on return.
    let mut lc: Option<Arc<lifecycle::Lifecycle>> = None;

    // Check if the current bucket has a configured lifecycle policy
    if true {
        match app.ilm.lifecycle_sys.Get(&cache.Info.Name).await {
            Ok(l) => {
                let l = Arc::new(l);
                err = None;
                if l.HasActiveRules("") {
                    cache.Info.lifeCycle = Some(l.clone());
                }
                lc = Some(l);
            }
            Err(e) => {
                err = Some(e);
            }
        }
    }

    // Check if the current bucket has replication configuration
    let mut rcfg: Option<Arc<replication::Config>> = None;
    match app.buckets.bucket_metadata_sys.GetReplicationConfig(ctx, &cache.Info.Name).await {
        Ok((r, _)) => {
            err = None;
            if r.HasActiveRules("", true) {
                match app.repl.bucket_target_sys.ListBucketTargets(ctx, &cache.Info.Name) {
                    Ok(tgts) => {
                        cache.Info.replication = replicationConfig {
                            Config: Some((*r).clone()),
                            remotes: Some(tgts),
                        };
                    }
                    Err(_) => {}
                }
            }
            rcfg = Some(r);
        }
        Err(e) => {
            err = Some(e);
        }
    }

    // Check if bucket is object locked.
    let lr = match app.buckets.bucket_object_lock_sys.Get(&cache.Info.Name).await {
        Ok(lr) => lr,
        Err(e) => {
            scannerLogOnceIf(ctx, Some(&e), &cache.Info.Name, &[]);
            finish(&Some(OwnedErr(&e)));
            return Err(e);
        }
    };

    let vcfg = app.buckets.bucket_versioning_sys.Get(&cache.Info.Name).await.ok();

    // return initialized object layer
    let objAPI = newObjectLayerFn();
    // object layer not initialized, return.
    let objAPI = match objAPI {
        None => {
            finish(&Some(PeerError::ServerNotInitialized.into()));
            return Err(PeerError::ServerNotInitialized.into());
        }
        Some(o) => o,
    };

    let (poolIdx, setIdx, _) = s.GetDiskLoc();

    let disks = match objAPI.GetDisks(poolIdx as i32, setIdx as i32) {
        Ok(d) => d,
        Err(e) => {
            finish(&Some(OwnedErr(&e)));
            return Err(e);
        }
    };

    cache.Info.updates = updates.clone();

    let sc = s.clone();
    let ctxc = ctx.clone();
    let objAPIc = objAPI.clone();
    let getSize: getSizeFn = Arc::new(move |mut item: scannerItem| -> Result<sizeSummary> {
        let s = &sc;
        let ctx = &ctxc;
        let objAPI = objAPIc.clone();
        // Look for `xl.meta/xl.json' at the leaf.
        if !item.Path.ends_with(&(SlashSeparator.to_string() + xlStorageFormatFile)) &&
            !item.Path.ends_with(&(SlashSeparator.to_string() + xlStorageFormatFileV1)) {
            // if no xl.meta/xl.json found, skip the file.
            return Err(StorageError::SkipFile.into());
        }
        let stopFn = svc.scanner.scanner_metrics.log(scannerMetricScanObject, &[&s.drivePath, &pathJoin(&[&item.bucket, &item.objectPath()])]);
        let mut res: HashMap<String, String> = HashMap::with_capacity(8);
        // defer func() { stopFn(res) }()
        let res = std::cell::RefCell::new(res);
        let _defer = scopeguard::guard((), |_| {
            stopFn(res.borrow().clone());
        });

        let doneSz = svc.scanner.scanner_metrics.timeSize(scannerMetricReadMetadata);
        let rd = s3lite_rt::block_on(s.readMetadata(ctx, &item.Path));
        let (buf, rerr) = match rd {
            Ok(b) => (b, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        doneSz(buf.len() as i32);
        res.borrow_mut().insert("metasize".to_string(), (buf.len() as i64).to_string());
        if let Some(err) = rerr {
            res.borrow_mut().insert("err".to_string(), err.to_string());
            return Err(StorageError::SkipFile.into());
        }

        // Remove filename which is the meta file.
        item.transformMetaDir();

        let fivs = getFileInfoVersions(&buf, &item.bucket, &item.objectPath(), false);
        metaDataPoolPut(buf);
        let fivs = match fivs {
            Ok(f) => f,
            Err(err) => {
                res.borrow_mut().insert("err".to_string(), err.to_string());
                return Err(StorageError::SkipFile.into());
            }
        };

        let versioned = vcfg.is_some() && vcfg.as_ref().unwrap().Versioned(&item.objectPath());
        let mut objInfos: Vec<ObjectInfo> = Vec::with_capacity(fivs.Versions.len());
        for (i, fi) in fivs.Versions.iter().enumerate() {
            objInfos.push(fi.ToObjectInfo(&item.bucket, &item.objectPath(), versioned));
        }
        let mut sizeS = sizeSummary::default();
        for tier in app.tiers.tier_config_mgr.ListTiers() {
            if sizeS.tiers.is_empty() {
                sizeS.tiers = HashMap::new();
            }
            sizeS.tiers.insert(tier.Name.clone(), tierStats::default());
        }
        if !sizeS.tiers.is_empty() {
            sizeS.tiers.insert(storageclass::STANDARD.to_string(), tierStats::default());
            sizeS.tiers.insert(storageclass::RRS.to_string(), tierStats::default());
        }

        // (Go checks `err != nil` here again; err is nil at this point.)

        let objPresent = Arc::new(AtomicBool::new(false));
        let objPresentC = objPresent.clone();
        s3lite_rt::block_on(item.applyActions(svc, ctx, objAPI, objInfos, lr.clone(), &mut sizeS, Some(Arc::new(move |oi: ObjectInfo, sz: i64, actualSz: i64, sizeS: &mut sizeSummary| {
            objPresentC.store(true, Ordering::SeqCst);
            if oi.DeleteMarker {
                sizeS.deleteMarkers += 1;
            }
            if oi.VersionID != "" && sz == actualSz {
                sizeS.versions += 1;
            }
            sizeS.totalSize += sz;

            // Skip tier accounting if object version is a delete-marker or a free-version
            // tracking deleted transitioned objects
            if oi.DeleteMarker || oi.TransitionedObject.FreeVersion {
                return;
            }
            let mut tier = oi.StorageClass.clone();
            if tier == "" {
                tier = storageclass::STANDARD.to_string(); // no SC means "STANDARD"
            }
            if oi.TransitionedObject.Status == lifecycle::TransitionComplete {
                tier = oi.TransitionedObject.Tier.clone();
            }
            if !sizeS.tiers.is_empty() {
                if let Some(st) = sizeS.tiers.get(&tier).cloned() {
                    sizeS.tiers.insert(tier, st.add(oi.tierStats()));
                }
            }
        }))));

        // apply tier sweep action on free versions
        for freeVer in fivs.FreeVersions.iter() {
            let oi = freeVer.ToObjectInfo(&item.bucket, &item.objectPath(), versioned);
            let done = svc.scanner.scanner_metrics.time(scannerMetricTierObjSweep);
            if let Some(es) = app.ilm.expiry_state.read().as_ref() {
                es.enqueueFreeVersion(oi);
            }
            done();
        }

        // These are rather expensive. Skip if nobody listens.
        if app.tele.trace.NumSubscribers(madmin::TraceScanner) > 0 {
            let mut res = res.borrow_mut();
            if fivs.FreeVersions.len() > 0 {
                res.insert("free-versions".to_string(), (fivs.FreeVersions.len() as i64).to_string());
            }

            if sizeS.versions > 0 {
                res.insert("versions".to_string(), sizeS.versions.to_string());
            }
            res.insert("size".to_string(), sizeS.totalSize.to_string());
            for (name, tier) in sizeS.tiers.iter() {
                res.insert(format!("tier-size-{}", name), tier.TotalSize.to_string());
                res.insert(format!("tier-versions-{}", name), (tier.NumVersions as i64).to_string());
            }
            if sizeS.failedCount > 0 {
                res.insert("repl-failed".to_string(), format!("{} versions, {} bytes", sizeS.failedCount, sizeS.failedSize));
            }
            if sizeS.pendingCount > 0 {
                res.insert("repl-pending".to_string(), format!("{} versions, {} bytes", sizeS.pendingCount, sizeS.pendingSize));
            }
            for (tgt, st) in sizeS.replTargetStats.iter() {
                res.insert(format!("repl-size-{}", tgt), st.replicatedSize.to_string());
                res.insert(format!("repl-count-{}", tgt), st.replicatedCount.to_string());
                if st.failedCount > 0 {
                    res.insert(format!("repl-failed-{}", tgt), format!("{} versions, {} bytes", st.failedCount, st.failedSize));
                }
                if st.pendingCount > 0 {
                    res.insert(format!("repl-pending-{}", tgt), format!("{} versions, {} bytes", st.pendingCount, st.pendingSize));
                }
            }
        }
        if !objPresent.load(Ordering::SeqCst) {
            // we return StorageError::IgnoreFileContrib to signal this function's
            // callers to skip this object's contribution towards
            // usage.
            return Err(StorageError::IgnoreFileContrib.into());
        }
        Ok(sizeS)
    });
    let (mut dataUsageInfo, derr) = scanDataFolder(svc, ctx, disks, s.clone(), cache, getSize, scanMode, weSleep).await;
    // defer xioutil.SafeClose(updates)
    xioutil::SafeClose(updates);
    // Go closes the channel for every holder at once. A Rust channel closes when the last Sender is dropped, and
    // cache.Info.updates (set above, kept by the cache that scanDataFolder returns) is a clone: left in place it
    // keeps the channel open, the caller's updates collector (erasureObjects.nsScanner) never sees the end of the
    // stream and the scanner stalls for good after its first bucket.
    dataUsageInfo.Info.updates = None;
    if let Err(e) = derr {
        finish(&Some(OwnedErr(&e)));
        return Err(e);
    }

    dataUsageInfo.Info.LastUpdate = Timestamp::now();
    finish(&None);
    Ok(dataUsageInfo)
}
