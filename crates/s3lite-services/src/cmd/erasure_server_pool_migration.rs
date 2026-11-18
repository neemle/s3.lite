//! PORT OF go-src/cmd/erasure-server-pool-migration.go (173 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;

// Go ctx.Err(): the context here is a CancellationToken
fn context_error(ctx: &Ctx) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
    } else {
        None
    }
}


pub(crate) fn migration_version_key(version_id: &str) -> String {
    if version_id.is_empty() || version_id == NULL_VERSION_ID {
        return NULL_VERSION_ID.to_string();
    }
    version_id.to_string()
}

impl ErasureObjects {
    // migrationReadQuorum requires enough online drives to intersect every
    // committed write quorum. All of those drives must be checked: a minority
    // remnant still prevents progress. Unknown set geometry tolerates no outages.
    pub(crate) fn migration_read_quorum(&self, disk_count: usize) -> usize {
        if self.set_drive_count == 0 || self.set_drive_count != disk_count || self.default_parity_count > self.set_drive_count / 2 {
            return disk_count;
        }
        self.default_r_quorum()
    }

    // countAbsentMigrationVersions counts snapshot versions that no online source drive
    // holds anymore, including free versions. A pool-level NotFound is insufficient:
    // the ordinary read path can return it for inconsistent metadata. Only readable
    // per-drive metadata (or physical absence) proves progress for another walk.
    // The caller holds the object's writer lock while checking the source.
    pub(crate) async fn count_absent_migration_versions(&self, ctx: &Ctx, bucket: &str, object: &str, versions: &[FileInfo]) -> Result<usize> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        if versions.is_empty() {
            return Ok(0);
        }
        let mut absent: HashMap<String, ()> = HashMap::with_capacity(versions.len());
        for version in versions {
            absent.insert(migration_version_key(&version.version_id), ());
        }
        let disks = self.get_disks();
        if disks.is_empty() {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[bucket, object]));
        }
        let read_quorum = self.migration_read_quorum(disks.len());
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
                    let (raw, err) = match disks[i].as_ref().unwrap().read_xl(ctx, bucket.to_string(), object.to_string(), false).await {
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
                            let (entries, err) = match disks[i].as_ref().unwrap().list_dir(ctx, String::new(), StoragePath::new(bucket.to_string(), object.to_string()), -1).await {
                                Ok(entries) => (entries, None),
                                Err(e) => (Vec::new(), Some(e)),
                            };
                            if let Some(err) = &err
                                && s3lite_errkit::has(err, &StorageError::DiskNotFound) {
                                    offline_i = true;
                                    return None;
                                }
                            if let Some(err) = err
                                && !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::VolumeNotFound) {
                                    return Some(err);
                                }
                            for entry in &entries {
                                if entry == XL_STORAGE_FORMAT_FILE || entry == XL_STORAGE_FORMAT_FILE_V1 {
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
                    let (fivs, err) = match get_all_file_info_versions(raw.buf.as_deref().unwrap_or_default(), bucket, object, false) {
                        Ok(fivs) => (fivs, None),
                        Err(e) => (FileInfoVersions::default(), Some(e)),
                    };
                    stored_i = fivs.versions;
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
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        for (i, err) in errs.into_iter().enumerate() {
            if let Some(err) = err {
                return Err(to_object_err(err, &[bucket, object]));
            }
            for version in &stored[i] {
                absent.remove(&migration_version_key(&version.version_id));
            }
        }
        let mut offline_count = 0;
        for is_unavailable in &offline {
            if *is_unavailable {
                offline_count += 1;
            }
        }
        if disks.len() - offline_count < read_quorum {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[bucket, object]));
        }
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        Ok(absent.len())
    }
}

impl ErasureServerPools {
    // countAbsentMigrationVersions checks ignored walk entries without authorizing
    // their deletion. A concurrent client delete may have uncovered child keys.
    pub(crate) async fn count_absent_migration_versions(&self, ctx: &Ctx, bucket: &str, object: &str, source: usize, versions: &[FileInfo]) -> Result<usize> {
        if let Some(error) = context_error(ctx) {
            return Err(error);
        }
        if versions.is_empty() {
            return Ok(0);
        }
        let object = encode_dir_object(object);
        let lk = self.new_ns_lock(bucket, &object);
        let lkctx = match lk.get_lock(ctx, &self.deps.operation_timeout).await {
            Ok(lkctx) => lkctx,
            Err(error) => {
                if let Some(cerr) = context_error(ctx) {
                    return Err(cerr);
                }
                return Err(error);
            }
        };
        let res = self.server_pools[source].get_hashed_set(&object).count_absent_migration_versions(&lkctx.context(), bucket, &object, versions).await;
        lk.unlock_exclusive(lkctx);
        res
    }
}

// migrationObjectMetadata restores tags removed from the read representation.
// Keep the original revision, including ordered empty states, for the existing
// locked reconciliation at PUT or multipart completion. Moving is not a new
// tagging mutation, and the write must not modify the reader's metadata map.
pub(crate) fn migration_object_metadata(oi: &ObjectInfo) -> HashMap<String, String> {
    let mut metadata = clone_mss(&oi.user_defined);
    metadata.remove(xhttp::AMZ_OBJECT_TAGGING);
    if !oi.user_tags.is_empty() {
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), oi.user_tags.clone());
    }
    metadata
}
