//! Inherent impl blocks of `FileInfo`/`ErasureInfo`/`ObjectInfo`/`ReplicateObjectInfo`/`MultipartInfo` that lived in other stems of
//! `cmd` (erasure_metadata, erasure_healing, bucket_lifecycle, bucket_replication_utils, object_api_utils, encryption_v1): an inherent
//! impl must sit in the crate of its type (W3 phase 2). The stems they came from keep only what needs services or globals.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use chrono::Utc;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication;
use crate::internal::http as xhttp;
use s3lite_kernel::domain::kernel::amztime;

// ObjectInfoTarget - what `FileInfo::ToObjectInfoFor` needs to know about the object it converts to.
pub struct ObjectInfoTarget<'a> {
    // opens the sealed part checksums of an encrypted object
    pub dec: &'a dyn MetaDecrypter,
    pub bucket: &'a str,
    pub object: &'a str,
    pub versioned: bool,
    // the SSE-C customer key, empty when the caller does not hold it
    pub ssec_key: &'a [u8],
}

impl FileInfo {
    // AddObjectPart - add a new object part in order.
    pub fn add_object_part(&mut self, part_number: i64, part_e_tag: &str, part_size: i64, actual_size: i64, mod_time: Timestamp, idx: Vec<u8>, checksums: HashMap<String, String>) {
        self.add_object_part_info(ObjectPartInfo {
            number: part_number as usize,
            e_tag: part_e_tag.to_string(),
            size: part_size,
            actual_size: actual_size,
            mod_time: mod_time,
            index: idx,
            checksums: if checksums.is_empty() { None } else { Some(checksums) },
            ..Default::default()
        });
    }

    // AddObjectPartInfo - add a new object part in order, a part with the same number is replaced.
    pub(crate) fn add_object_part_info(&mut self, part_info: ObjectPartInfo) {
        // Update part info if it already exists.
        if let Some(existing) = self.parts.iter_mut().find(|p| p.number == part_info.number) {
            *existing = part_info;
            return;
        }

        // Proceed to include new part info.
        self.parts.push(part_info);

        // Parts in FileInfo should be in sorted order by part number.
        self.parts.sort_by(|a, b| a.number.cmp(&b.number));
    }

    // ObjectToPartOffset - translate offset of an object to offset of its individual part.
    pub fn object_to_part_offset(&self, ctx: &Ctx, offset: i64) -> Result<(usize, i64)> {
        if offset == 0 {
            // Special case - if offset is 0, then partIndex and partOffset are always 0.
            return Ok((0, 0));
        }
        let mut part_offset = offset;
        // Seek until object offset maps to a particular part offset.
        for (i, part) in self.parts.iter().enumerate() {
            // Offset is smaller than size we have reached the proper part offset.
            if part_offset < part.size {
                return Ok((i, part_offset));
            }
            // Continue to towards the next part.
            part_offset -= part.size;
        }
        internal_log_if(ctx, Error::from(InvalidRange::default()), &[]);
        // Offset beyond the size of the object return InvalidRange.
        Err(InvalidRange::default().into())
    }
}

impl FileInfo {
    // HasNegativePartSize reports whether any part claims a negative size.
    //
    // Such metadata is never legitimate, and it is not merely cosmetic: a negative
    // length floors both terms of ShardFileSize to zero, and checkPart's only
    // integrity test is "st.Size() < expectedSize". A zero expectation is therefore
    // satisfied by every file that exists, including a truncated shard, so the part
    // is reported intact and a heal driven by the result skips the repair it should
    // have performed.
    //
    // Note this holds even when the erasure parameters are entirely valid, so
    // FileInfo.IsValid() - the check healing itself trusts - does not catch it.
    pub fn has_negative_part_size(&self) -> bool {
        for p in self.parts.iter() {
            if p.size < 0 {
                return true;
            }
        }
        false
    }

    // IsValid - tells if erasure info fields are valid.
    pub fn is_valid(&self) -> bool {
        if self.deleted {
            // Delete marker has no data, no need to check
            // for erasure coding information
            return true;
        }
        let data_blocks = self.erasure.data_blocks;
        let parity_blocks = self.erasure.parity_blocks;
        let correct_indexes = self.erasure.index > 0 &&
            self.erasure.index <= data_blocks + parity_blocks &&
            self.erasure.distribution.len() == (data_blocks + parity_blocks);
        (data_blocks >= parity_blocks) &&
            (data_blocks > 0) &&
            correct_indexes
    }

    // ToObjectInfo - Converts metadata to object info; `dec` opens the sealed part checksums of an encrypted object. An
    // SSE-C object keeps its part checksums sealed (the customer key is not known here): use `ToObjectInfoFor` when
    // the caller has it, or `decryptPartsChecksums(headers)`.
    pub fn to_object_info(&self, dec: &dyn MetaDecrypter, bucket: &str, object: &str, versioned: bool) -> ObjectInfo {
        self.to_object_info_for(&ObjectInfoTarget { dec, bucket, object, versioned, ssec_key: &[] })
    }

    // ToObjectInfoFor is ToObjectInfo for a caller that holds the SSE-C customer key (`target.ssecKey`): the part
    // checksums of an SSE-C object are decrypted with it instead of being dropped.
    pub fn to_object_info_for(&self, target: &ObjectInfoTarget<'_>) -> ObjectInfo {
        let file_info = self;
        let object = decode_dir_object(target.object);
        let mut obj_info = file_info.base_object_info(target.bucket, &object, target.versioned);

        if let Some(exp) = file_info.metadata.get("expires")
            && let Ok(t) = amztime::parse_header(exp) {
                obj_info.expires = Timestamp(t.with_timezone(&Utc));
            }

        // Extract etag from metadata.
        obj_info.e_tag = extract_e_tag(&file_info.metadata);

        // Add user tags to the object info
        let tags = file_info.metadata_value(xhttp::AMZ_OBJECT_TAGGING);
        if tags.len() != 0 {
            obj_info.user_tags = tags;
        }

        file_info.fill_replication_info(&mut obj_info);

        obj_info.transitioned_object = TransitionedObject {
            name: file_info.transitioned_obj_name.clone(),
            version_id: file_info.transition_version_id.clone(),
            status: file_info.transition_status.clone(),
            free_version: file_info.tier_free_version(),
            tier: file_info.transition_tier.clone(),
        };

        // etag/md5Sum has already been extracted. We need to
        // remove to avoid it from appearing as part of
        // response headers. e.g, X-Minio-* or X-Amz-*.
        // Tags have also been extracted, we remove that as well.
        obj_info.user_defined = clean_metadata(file_info.metadata.clone());

        // All the parts per object.
        obj_info.parts = file_info.parts.clone();

        obj_info.storage_class = file_info.object_storage_class();

        file_info.fill_restore_status(&mut obj_info);
        obj_info.checksum = file_info.checksum.clone().unwrap_or_default();
        obj_info.decrypt_stored_parts_checksums_with(target.dec, target.ssec_key);
        obj_info.inlined = file_info.inline_data();
        // Success.
        obj_info
    }

    // metadataValue - the metadata value of key `k`, empty when it is not set.
    fn metadata_value(&self, key: &str) -> String {
        self.metadata.get(key).cloned().unwrap_or_default()
    }

    // baseObjectInfo - the object info fields that are copied straight from the file info.
    fn base_object_info(&self, bucket: &str, object: &str, versioned: bool) -> ObjectInfo {
        let file_info = self;
        let mut version_id = file_info.version_id.clone();
        if versioned && version_id == "" {
            version_id = NULL_VERSION_ID.to_string();
        }

        ObjectInfo {
            is_dir: has_suffix(object, SLASH_SEPARATOR),
            bucket: bucket.to_string(),
            name: object.to_string(),
            parity_blocks: file_info.erasure.parity_blocks as i32,
            data_blocks: file_info.erasure.data_blocks as i32,
            version_id: version_id,
            is_latest: file_info.is_latest,
            delete_marker: file_info.deleted,
            size: file_info.size,
            mod_time: file_info.mod_time.clone(),
            legacy: file_info.xlv1,
            content_type: file_info.metadata_value("content-type"),
            content_encoding: file_info.metadata_value("content-encoding"),
            num_versions: file_info.num_versions as i32,
            successor_mod_time: file_info.successor_mod_time.clone(),
            cache_control: file_info.metadata_value("cache-control"),
            ..Default::default()
        }
    }

    // fillReplicationInfo - adds the replication and version purge status to the object info.
    fn fill_replication_info(&self, obj_info: &mut ObjectInfo) {
        let file_info = self;
        obj_info.replication_status_internal = file_info.replication_state.replication_status_internal.clone();
        obj_info.version_purge_status_internal = file_info.replication_state.version_purge_status_internal.clone();
        obj_info.replication_status = file_info.replication_status();
        // overlay x-amx-replication-status if present for replicas
        if obj_info.replication_status.empty()
            && let Some(state) = file_info.metadata.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS)
            && *state == replication::REPLICA.to_string() {
                obj_info.replication_status = replication::StatusType(state.clone());
            }
        obj_info.version_purge_status = file_info.version_purge_status();
    }

    // fillRestoreStatus - set restore status for transitioned object
    fn fill_restore_status(&self, obj_info: &mut ObjectInfo) {
        if let Some(restore_hdr) = self.metadata.get(xhttp::AMZ_RESTORE)
            && let Ok(restore_status) = parse_restore_obj_status(restore_hdr) {
                obj_info.restore_ongoing = restore_status.ongoing();
                obj_info.restore_expires = restore_status.expiry().0;
            }
    }

    // objectStorageClass - the storage class: the transition tier, else the stored one, else the default.
    fn object_storage_class(&self) -> String {
        if self.transition_tier != "" {
            self.transition_tier.clone()
        } else if let Some(sc) = self.metadata.get(xhttp::AMZ_STORAGE_CLASS) {
            sc.clone()
        } else {
            GLOBAL_SRV_DEFAULT_STORAGE_CLASS.to_string()
        }
    }

    // TransitionInfoEquals returns true if transition related information are equal, false otherwise.
    pub(crate) fn transition_info_equals(&self, ofi: &FileInfo) -> bool {
        if self.transition_status != ofi.transition_status ||
            self.transition_tier != ofi.transition_tier ||
            self.transitioned_obj_name != ofi.transitioned_obj_name ||
            self.transition_version_id != ofi.transition_version_id {
            return false;
        }
        true
    }

}

impl ErasureInfo {
    // GetChecksumInfo - get checksum of a part.
    pub fn get_checksum_info(&self, part_number: i64) -> ChecksumInfo {
        for sum in self.checksums.iter() {
            if sum.part_number as i64 == part_number {
                // Return the checksum
                return sum.clone();
            }
        }
        ChecksumInfo { algorithm: DEFAULT_BITROT_ALGORITHM, ..Default::default() }
    }

    // ShardFileSize - returns final erasure size from original size.
    pub fn shard_file_size(&self, total_length: i64) -> i64 {
        if total_length == 0 {
            return 0;
        }
        if total_length == -1 {
            return -1;
        }
        // ErasureInfo can arrive zero-valued from an untrusted internode payload:
        // CheckParts and VerifyFile hand a wire-supplied FileInfo straight here.
        // A zero BlockSize would panic with an integer divide-by-zero, and
        // CheckParts evaluates this inside xioutil.WithDeadline - a bare goroutine
        // whose panic no recover() can reach, taking the whole process down.
        if self.block_size <= 0 || self.data_blocks <= 0 {
            return 0;
        }
        let num_shards = total_length / self.block_size;
        let last_block_size = total_length % self.block_size;
        let last_shard_size = ceil_frac(last_block_size, self.data_blocks as i64);
        num_shards * self.shard_size() + last_shard_size
    }

    // ShardSize - returns actual shared size from erasure blockSize.
    pub fn shard_size(&self) -> i64 {
        ceil_frac(self.block_size, self.data_blocks as i64)
    }
}

impl FileInfo {
    // SetTierFreeVersionID sets free-version's versionID. This method is used by
    // object layer to pass down a versionID to set for a free-version that may be
    // created.
    pub fn set_tier_free_version_id(&mut self, version_id: &str) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID), version_id.to_string());
    }

    // TierFreeVersionID returns the free-version's version id.
    pub fn tier_free_version_id(&self) -> String {
        self.metadata.get(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID)).cloned().unwrap_or_default()
    }

    // SetTierFreeVersion sets fi as a free-version. This method is used by
    // lower layers to indicate a free-version.
    pub fn set_tier_free_version(&mut self) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER), String::new());
    }

    // SetSkipTierFreeVersion indicates to skip adding a tier free version id.
    // Note: Used only when expiring tiered objects and the remote content has
    // already been scheduled for deletion
    pub fn set_skip_tier_free_version(&mut self) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_SKIP_FVID), String::new());
    }

    // SkipTierFreeVersion returns true if set, false otherwise.
    // See SetSkipTierVersion for its purpose.
    pub(crate) fn skip_tier_free_version(&self) -> bool {
        self.metadata.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_SKIP_FVID))
    }

    // TierFreeVersion returns true if version is a free-version.
    pub fn tier_free_version(&self) -> bool {
        self.metadata.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER))
    }

    // IsRestoreObjReq returns true if fi corresponds to a RestoreObject request.
    pub fn is_restore_obj_req(&self) -> bool {
        if let Some(restore_hdr) = self.metadata.get(xhttp::AMZ_RESTORE)
            && let Ok(restore_status) = parse_restore_obj_status(restore_hdr)
                && !restore_status.ongoing() {
                    return true;
                }
        false
    }

    // VersionPurgeStatus returns overall version purge status for this object version across targets
    pub fn version_purge_status(&self) -> VersionPurgeStatusType {
        self.replication_state.composite_version_purge_status()
    }

    // ReplicationStatus returns overall version replication status for this object version across targets
    pub fn replication_status(&self) -> replication::StatusType {
        self.replication_state.composite_replication_status()
    }

    // DeleteMarkerReplicationStatus returns overall replication status for this delete marker version across targets
    pub fn delete_marker_replication_status(&self) -> replication::StatusType {
        if self.deleted {
            return self.replication_state.composite_replication_status();
        }
        replication::StatusType(String::new())
    }
}

impl FileInfo {
    // SetHealing marks object (version) as being healed.
    // Note: this is to be used only from healObject
    pub fn set_healing(&mut self) {
        self.metadata.insert(X_SRV_HEALING.clone(), "true".to_string());
    }

    // Healing returns true if object is being healed (i.e fi is being passed down
    // from healObject)
    pub fn healing(&self) -> bool {
        self.metadata.contains_key(&*X_SRV_HEALING)
    }

    // SetDataMov marks object (version) as being currently
    // in movement, such as decommissioning or rebalance.
    pub fn set_data_mov(&mut self) {
        self.metadata.insert(X_SRV_DATA_MOV.clone(), "true".to_string());
    }

    // DataMov returns true if object is being in movement
    pub(crate) fn data_mov(&self) -> bool {
        self.metadata.contains_key(&*X_SRV_DATA_MOV)
    }
}

impl FileInfo {
    // IsRemote returns true if this object version's contents are in its remote
    // tier.
    pub fn is_remote(&self) -> bool {
        if self.transition_status != lifecycle::TRANSITION_COMPLETE {
            return false;
        }
        !is_restored_object_on_disk(&self.metadata)
    }
}

impl FileInfo {
    // deleteAllTierRefuses: see tierRefusesDeleteAll.
    pub fn delete_all_tier_refuses(&self) -> bool {
        tier_refuses_delete_all(self.tier_free_version(), &self.transition_status, &self.transition_tier, &self.transitioned_obj_name)
    }
}

// tierRefusesDeleteAll reports whether a version with these transition
// fields makes the purge refuse its key: any version that is not a free
// version and is transitioned, being transitioned, or restored. A free
// version only records a remote object for the tier cleanup.
pub fn tier_refuses_delete_all(is_free_version: bool, status: &str, tier: &str, remote: &str) -> bool {
    !is_free_version && (status != "" || tier != "" || remote != "")
}

