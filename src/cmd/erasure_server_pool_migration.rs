//! PORT OF go-src/cmd/erasure-server-pool-migration.go (173 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::Context;
use crate::vendor::errors; // Go stdlib errors: Is
use crate::vendor::context;
use crate::internal::http as xhttp;
use crate::pkg::sync::errgroup;

// Go ctx.Err(): the context here is a CancellationToken
fn ctx_Err(ctx: &Context) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(context::Canceled.clone_err())
    } else {
        None
    }
}


pub fn migrationVersionKey(versionID: &str) -> String {
    if versionID == "" || versionID == nullVersionID {
        return nullVersionID.to_string();
    }
    versionID.to_string()
}

impl erasureObjects {
    // migrationReadQuorum requires enough online drives to intersect every
    // committed write quorum. All of those drives must be checked: a minority
    // remnant still prevents progress. Unknown set geometry tolerates no outages.
    pub fn migrationReadQuorum(&self, diskCount: usize) -> usize {
        if self.setDriveCount <= 0 || self.setDriveCount != diskCount || self.defaultParityCount < 0 || self.defaultParityCount > self.setDriveCount / 2 {
            return diskCount;
        }
        self.defaultRQuorum()
    }

    // countAbsentMigrationVersions counts snapshot versions that no online source drive
    // holds anymore, including free versions. A pool-level NotFound is insufficient:
    // the ordinary read path can return it for inconsistent metadata. Only readable
    // per-drive metadata (or physical absence) proves progress for another walk.
    // The caller holds the object's writer lock while checking the source.
    pub async fn countAbsentMigrationVersions(&self, ctx: &Context, bucket: &str, object: &str, versions: &[FileInfo]) -> Result<usize> {
        if let Some(err) = ctx_Err(ctx) {
            return Err(err);
        }
        if versions.len() == 0 {
            return Ok(0);
        }
        let mut absent: HashMap<String, ()> = HashMap::with_capacity(versions.len());
        for version in versions {
            absent.insert(migrationVersionKey(&version.VersionID), ());
        }
        let disks = self.getDisks();
        if disks.len() == 0 {
            return Err(toObjectErr(anyhow::Error::new(ErasureError::ReadQuorum), &[bucket, object]));
        }
        let readQuorum = self.migrationReadQuorum(disks.len());
        let mut offline: Vec<bool> = vec![false; disks.len()];
        let mut stored: Vec<Vec<FileInfo>> = vec![Vec::new(); disks.len()];
        // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
        let results: Vec<(bool, Vec<FileInfo>, Option<Error>)> = futures::future::join_all((0..disks.len()).map(|i| {
            let disks = &disks;
            async move {
                let mut offline_i = false;
                let mut stored_i: Vec<FileInfo> = Vec::new();
                let err: Option<Error> = async {
                    if disks[i].is_none() {
                        offline_i = true;
                        return None;
                    }
                    let (raw, err) = match disks[i].as_ref().unwrap().ReadXL(ctx, bucket.to_string(), object.to_string(), false).await {
                        Ok(raw) => (Some(raw), None),
                        Err(e) => (None, Some(e)),
                    };
                    if let Some(err) = &err {
                        if s3lite_errkit::has(err, &StorageError::DiskNotFound) {
                            offline_i = true;
                            return None;
                        }
                        if s3lite_errkit::has(err, &StorageError::FileNotFound) {
                            // ReadXL also returns NotFound for an empty xl.meta, and may
                            // ignore legacy metadata. Confirm physical absence before using
                            // that result as progress. This does not descend into child keys.
                            // Both reads run in parallel across drives, once per object.
                            let (entries, err) = match disks[i].as_ref().unwrap().ListDir(ctx, String::new(), StoragePath::new(bucket.to_string(), object.to_string()), -1).await {
                                Ok(entries) => (entries, None),
                                Err(e) => (Vec::new(), Some(e)),
                            };
                            if let Some(err) = &err {
                                if s3lite_errkit::has(err, &StorageError::DiskNotFound) {
                                    offline_i = true;
                                    return None;
                                }
                            }
                            if let Some(err) = err {
                                if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::VolumeNotFound) {
                                    return Some(err);
                                }
                            }
                            for entry in &entries {
                                if entry == xlStorageFormatFile || entry == xlStorageFormatFileV1 {
                                    return Some(anyhow::Error::new(StorageError::FileCorrupt));
                                }
                            }
                            return None;
                        }
                        if s3lite_errkit::has(err, &StorageError::VolumeNotFound) {
                            return None;
                        }
                    }
                    if let Some(err) = err {
                        return Some(err);
                    }
                    let raw = raw.unwrap();
                    // allParts=false omits part details, not free versions. Decode every
                    // version before concluding absence, so corrupt metadata fails closed.
                    let (fivs, err) = match getAllFileInfoVersions(raw.Buf.as_deref().unwrap_or_default(), bucket, object, false) {
                        Ok(fivs) => (fivs, None),
                        Err(e) => (FileInfoVersions::default(), Some(e)),
                    };
                    stored_i = fivs.Versions;
                    err
                }.await;
                (offline_i, stored_i, err)
            }
        })).await;
        let mut errs: Vec<Option<Error>> = Vec::with_capacity(disks.len());
        for (i, (offline_i, stored_i, err)) in results.into_iter().enumerate() {
            offline[i] = offline_i;
            stored[i] = stored_i;
            errs.push(err);
        }
        if let Some(err) = ctx_Err(ctx) {
            return Err(err);
        }
        for (i, err) in errs.into_iter().enumerate() {
            if let Some(err) = err {
                return Err(toObjectErr(err, &[bucket, object]));
            }
            for version in &stored[i] {
                absent.remove(&migrationVersionKey(&version.VersionID));
            }
        }
        let mut offlineCount = 0;
        for isUnavailable in &offline {
            if *isUnavailable {
                offlineCount += 1;
            }
        }
        if disks.len() - offlineCount < readQuorum {
            return Err(toObjectErr(anyhow::Error::new(ErasureError::ReadQuorum), &[bucket, object]));
        }
        if let Some(err) = ctx_Err(ctx) {
            return Err(err);
        }
        Ok(absent.len())
    }
}

impl erasureServerPools {
    // countAbsentMigrationVersions checks ignored walk entries without authorizing
    // their deletion. A concurrent client delete may have uncovered child keys.
    pub async fn countAbsentMigrationVersions(&self, ctx: &Context, bucket: &str, object: &str, source: usize, versions: &[FileInfo]) -> Result<usize> {
        if let Some(err) = ctx_Err(ctx) {
            return Err(err);
        }
        if versions.len() == 0 {
            return Ok(0);
        }
        let object = encodeDirObject(object);
        let lk = self.NewNSLock(bucket, &object);
        let lkctx = match lk.GetLock(ctx, &globalOperationTimeout).await {
            Ok(lkctx) => lkctx,
            Err(err) => {
                if let Some(cerr) = ctx_Err(ctx) {
                    return Err(cerr);
                }
                return Err(err);
            }
        };
        let res = self.serverPools[source].getHashedSet(&object).countAbsentMigrationVersions(&lkctx.Context(), bucket, &object, versions).await;
        lk.Unlock(lkctx);
        res
    }
}

// migrationObjectMetadata restores tags removed from the read representation.
// Keep the original revision, including ordered empty states, for the existing
// locked reconciliation at PUT or multipart completion. Moving is not a new
// tagging mutation, and the write must not modify the reader's metadata map.
pub fn migrationObjectMetadata(oi: &ObjectInfo) -> HashMap<String, String> {
    let mut metadata = cloneMSS(&oi.UserDefined);
    metadata.remove(xhttp::AmzObjectTagging);
    if oi.UserTags != "" {
        metadata.insert(xhttp::AmzObjectTagging.to_string(), oi.UserTags.clone());
    }
    metadata
}
