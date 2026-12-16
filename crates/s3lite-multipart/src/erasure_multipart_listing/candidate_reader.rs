use crate::prelude::*;
use crate::*;
use crate::erasure_multipart_listing::multipart_scan::MultipartScan;
use crate::erasure_multipart_listing::multipart_scan_start::multipart_legacy_identity;
use crate::erasure_multipart_listing::disk_list::DiskList;
use crate::erasure_multipart_listing::candidate_read::CandidateRead;

/// The read of one candidate upload directory (`<hash>/<upload uuid>`) from all drives of a set.
pub struct CandidateReader<'a> {
    pub(super) set: &'a ErasureObjects,
    pub(super) scan: &'a MultipartScan,
    pub(super) bucket: &'a str,
    pub(super) candidate: &'a str,
    pub(super) sha_dir: &'a str,
    pub(super) upload_uuid: &'a str,
}

impl<'a> CandidateReader<'a> {
pub(super) fn new(set: &'a ErasureObjects, scan: &'a MultipartScan, bucket: &'a str, candidate: &'a str) -> Result<Self> {
        // strings.Cut(candidate, SlashSeparator)
        let (sha_dir, upload_uuid) = candidate.split_once(SLASH_SEPARATOR).unwrap_or((candidate, ""));
        if sha_dir.is_empty() || upload_uuid.is_empty() || upload_uuid.contains(SLASH_SEPARATOR) {
            return Err(MultipartListingError::MultipartListingIdentity.into());
        }
        Ok(Self { set, scan, bucket, candidate, sha_dir, upload_uuid })
    }

fn check_not_cancelled(&self) -> Result<()> {
        if self.scan.ctx.err().is_some() { Err(SlowDown {}.into()) } else { Ok(()) }
    }

pub(super) async fn read(&self, source: Option<&dyn StorageAPI>) -> Result<CandidateRead> {
        if self.is_of_other_bucket(source).await {
            return Ok((MultipartInfo::default(), false, false));
        }
        self.check_not_cancelled()?;
        // defer func() { <-s.metadataSlots }() -- the permit is dropped on return
        let _permit = tokio::select! {
            permit = self.scan.metadata_slots.acquire() => permit.unwrap(),
            _ = self.scan.ctx.cancelled() => {
                return Err(SlowDown {}.into());
            }
        };
        let disks = (self.set.get_disks)();
        let (metadata, mut errs) = read_all_file_info(&self.scan.ctx, &disks, &VersionSource { origbucket: self.bucket, bucket: self.set.sys().multipart(), object: self.candidate, version_id: "", read_data: false, healing: false }).await;
        if self.scan.preflight
            && let Some(oldest_legacy) = self.legacy_diagnosis(&metadata, &mut errs)?
        {
            return Ok((oldest_legacy, false, true));
        }
        self.certify(&disks, &metadata, &mut errs)
    }

/// Checks the hash before using even a single source drive to exclude another bucket.
    async fn is_of_other_bucket(&self, source: Option<&dyn StorageAPI>) -> bool {
        let Some(source) = source else {
            return false;
        };
        if self.scan.preflight | self.bucket.is_empty() {
            return false;
        }
        let location = VersionLoc { origvolume: self.bucket.to_string(), path: StoragePath::new(self.set.sys().multipart().to_string(), self.candidate.to_string()), version_id: String::new() };
        let Ok(file_info) = source.read_version(&self.scan.ctx, location, ReadOptions::default()).await else {
            return false;
        };
        let (stored_bucket, _, valid) = self.set.multipart_identity(&file_info, self.sha_dir);
        valid && stored_bucket != self.bucket
    }

/// The diagnostic counts even a single readable legacy copy; the oldest one is returned. It does not
    /// gate listing; unreadable copies still prevent a complete diagnosis.
    fn legacy_diagnosis(&self, metadata: &[FileInfo], errs: &mut [Option<Error>]) -> Result<Option<MultipartInfo>> {
        let mut oldest: Option<MultipartInfo> = None;
        let native_id = self.set.deps.layout.upload_started_ns(self.upload_uuid).is_some();
        for (file_info, err_slot) in metadata.iter().zip(errs.iter_mut()) {
            let Some(info) = self.legacy_copy(file_info, err_slot, native_id)? else {
                continue;
            };
            if oldest.as_ref().is_none_or(|known| info.initiated < known.initiated) {
                oldest = Some(info);
            }
        }
        Ok(oldest)
    }

/// The upload a drive holds when its copy is a legacy one; none when the copy is not legacy or was not found.
    fn legacy_copy(&self, file_info: &FileInfo, err_slot: &mut Option<Error>, native_id: bool) -> Result<Option<MultipartInfo>> {
        if let Some(err) = err_slot.take() {
            if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) {
                return Err(err);
            }
            *err_slot = Some(err);
            return Ok(None);
        }
        let (stored_bucket, stored_object, valid) = self.set.multipart_identity(file_info, self.sha_dir);
        let is_legacy = multipart_legacy_identity(file_info);
        if !is_legacy && (!valid || !native_id) {
            return Err(anyhow::Error::new(MultipartListingError::MultipartListingIdentity));
        }
        Ok(is_legacy.then(|| multipart_upload_info(self.set.deps.layout.as_ref(), &self.set.deps.node.deployment_id(), &stored_bucket, &stored_object, self.upload_uuid, file_info.mod_time)))
    }

/// Picks the upload the quorum of the drives agrees on.
    fn certify(&self, disks: &DiskList, metadata: &[FileInfo], errs: &mut Vec<Option<Error>>) -> Result<CandidateRead> {
        let ctx = &self.scan.ctx;
        let (read_quorum, _) = object_quorum_from_meta(ctx, metadata, errs, self.set.default_parity_count as i64)?;
        let (_, mod_time, etag) = list_online_disks(disks, metadata, errs, read_quorum);
        if let Some(err) = reduce_read_quorum_errs(ctx, errs, &OBJECT_OP_IGNORED_ERRS, read_quorum) {
            return Err(err);
        }
        let file_info = pick_valid_file_info(ctx, metadata, mod_time, &etag, read_quorum)?;
        // The generic metadata quorum does not compare these identity fields.
        // Contradictory readable copies cannot certify a historical upload: picking
        // a copy with missing fields must not silently hide a new-format record.
        let legacy = multipart_legacy_identity(&file_info);
        let (stored_bucket, stored_object, valid) = self.set.multipart_identity(&file_info, self.sha_dir);
        for (other, err) in metadata.iter().zip(errs.iter()) {
            if err.is_some() || !other.is_valid() {
                continue;
            }
            let identity_differs = other.metadata.get(MULTIPART_META_BUCKET).cloned().unwrap_or_default() != stored_bucket || other.metadata.get(MULTIPART_META_OBJECT).cloned().unwrap_or_default() != stored_object;
            if multipart_legacy_identity(other) != legacy || (!legacy && identity_differs) {
                return Err(anyhow!("{}: inconsistent copies at {}", MultipartListingError::MultipartListingIdentity, self.candidate));
            }
        }
        let info = multipart_upload_info(self.set.deps.layout.as_ref(), &self.set.deps.node.deployment_id(), &stored_bucket, &stored_object, self.upload_uuid, file_info.mod_time);
        if legacy {
            return Ok((info, false, true));
        }
        if !valid || self.set.deps.layout.upload_started_ns(self.upload_uuid).is_none() {
            return Err(anyhow!("{}: {}", MultipartListingError::MultipartListingIdentity, self.candidate));
        }
        if !self.bucket.is_empty() & (self.bucket != stored_bucket) {
            return Ok((MultipartInfo::default(), false, false));
        }
        Ok((info, true, false))
    }
}
