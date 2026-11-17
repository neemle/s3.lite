//! Inherent impl blocks of `FileInfo`/`ErasureInfo`/`ObjectInfo`/`ReplicateObjectInfo`/`MultipartInfo` that lived in other stems of
//! `cmd` (erasure_metadata, erasure_healing, bucket_lifecycle, bucket_replication_utils, object_api_utils, encryption_v1): an inherent
//! impl must sit in the crate of its type (W3 phase 2). The stems they came from keep only what needs services or globals.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication;
use crate::internal::crypto;
use crate::internal::http as xhttp;
use crate::internal::hash;
use s3lite_kernel::domain::kernel::amztime;

// ObjectInfoTarget - what `FileInfo::ToObjectInfoFor` needs to know about the object it converts to.
pub struct ObjectInfoTarget<'a> {
    // opens the sealed part checksums of an encrypted object
    pub dec: &'a dyn MetaDecrypter,
    pub bucket: &'a str,
    pub object: &'a str,
    pub versioned: bool,
    // the SSE-C customer key, empty when the caller does not hold it
    pub ssecKey: &'a [u8],
}

impl FileInfo {
    // AddObjectPart - add a new object part in order.
    pub fn AddObjectPart(&mut self, partNumber: i64, partETag: &str, partSize: i64, actualSize: i64, modTime: Timestamp, idx: Vec<u8>, checksums: HashMap<String, String>) {
        self.AddObjectPartInfo(ObjectPartInfo {
            Number: partNumber as usize,
            ETag: partETag.to_string(),
            Size: partSize,
            ActualSize: actualSize,
            ModTime: modTime,
            Index: idx,
            Checksums: if checksums.is_empty() { None } else { Some(checksums) },
            ..Default::default()
        });
    }

    // AddObjectPartInfo - add a new object part in order, a part with the same number is replaced.
    pub fn AddObjectPartInfo(&mut self, partInfo: ObjectPartInfo) {
        // Update part info if it already exists.
        if let Some(existing) = self.Parts.iter_mut().find(|p| p.Number == partInfo.Number) {
            *existing = partInfo;
            return;
        }

        // Proceed to include new part info.
        self.Parts.push(partInfo);

        // Parts in FileInfo should be in sorted order by part number.
        self.Parts.sort_by(|a, b| a.Number.cmp(&b.Number));
    }

    // ObjectToPartOffset - translate offset of an object to offset of its individual part.
    pub fn ObjectToPartOffset(&self, ctx: &Ctx, offset: i64) -> Result<(usize, i64)> {
        if offset == 0 {
            // Special case - if offset is 0, then partIndex and partOffset are always 0.
            return Ok((0, 0));
        }
        let mut partIndex: usize = 0;
        let mut partOffset = offset;
        // Seek until object offset maps to a particular part offset.
        for (i, part) in self.Parts.iter().enumerate() {
            partIndex = i;
            // Offset is smaller than size we have reached the proper part offset.
            if partOffset < part.Size {
                return Ok((partIndex, partOffset));
            }
            // Continue to towards the next part.
            partOffset -= part.Size;
        }
        internalLogIf(ctx, Error::from(InvalidRange::default()), &[]);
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
    pub fn HasNegativePartSize(&self) -> bool {
        for p in self.Parts.iter() {
            if p.Size < 0 {
                return true;
            }
        }
        false
    }

    // IsValid - tells if erasure info fields are valid.
    pub fn IsValid(&self) -> bool {
        if self.Deleted {
            // Delete marker has no data, no need to check
            // for erasure coding information
            return true;
        }
        let dataBlocks = self.Erasure.DataBlocks;
        let parityBlocks = self.Erasure.ParityBlocks;
        let correctIndexes = self.Erasure.Index > 0 &&
            self.Erasure.Index <= dataBlocks + parityBlocks &&
            self.Erasure.Distribution.len() == (dataBlocks + parityBlocks);
        (dataBlocks >= parityBlocks) &&
            (dataBlocks > 0) && (parityBlocks >= 0) &&
            correctIndexes
    }

    // ToObjectInfo - Converts metadata to object info; `dec` opens the sealed part checksums of an encrypted object. An
    // SSE-C object keeps its part checksums sealed (the customer key is not known here): use `ToObjectInfoWithKey` when
    // the caller has it, or `decryptPartsChecksums(headers)`.
    pub fn ToObjectInfo(&self, dec: &dyn MetaDecrypter, bucket: &str, object: &str, versioned: bool) -> ObjectInfo {
        self.ToObjectInfoFor(&ObjectInfoTarget { dec, bucket, object, versioned, ssecKey: &[] })
    }

    // ToObjectInfoWithKey is ToObjectInfo for a caller that holds the SSE-C customer key `ssecKey`: the part checksums
    // of an SSE-C object are decrypted with it instead of being dropped.
    pub fn ToObjectInfoWithKey(&self, dec: &dyn MetaDecrypter, bucket: &str, object: &str, versioned: bool, ssecKey: &[u8]) -> ObjectInfo {
        self.ToObjectInfoFor(&ObjectInfoTarget { dec, bucket, object, versioned, ssecKey })
    }

    // ToObjectInfoFor is ToObjectInfoWithKey with its arguments gathered in an ObjectInfoTarget.
    pub fn ToObjectInfoFor(&self, target: &ObjectInfoTarget<'_>) -> ObjectInfo {
        let fi = self;
        let object = decodeDirObject(target.object);
        let mut objInfo = fi.baseObjectInfo(target.bucket, &object, target.versioned);

        if let Some(exp) = fi.Metadata.get("expires")
            && let Ok(t) = amztime::ParseHeader(exp) {
                objInfo.Expires = Timestamp(t.with_timezone(&Utc));
            }

        // Extract etag from metadata.
        objInfo.ETag = extractETag(&fi.Metadata);

        // Add user tags to the object info
        let tags = fi.metadataValue(xhttp::AmzObjectTagging);
        if tags.len() != 0 {
            objInfo.UserTags = tags;
        }

        fi.fillReplicationInfo(&mut objInfo);

        objInfo.TransitionedObject = TransitionedObject {
            Name: fi.TransitionedObjName.clone(),
            VersionID: fi.TransitionVersionID.clone(),
            Status: fi.TransitionStatus.clone(),
            FreeVersion: fi.TierFreeVersion(),
            Tier: fi.TransitionTier.clone(),
        };

        // etag/md5Sum has already been extracted. We need to
        // remove to avoid it from appearing as part of
        // response headers. e.g, X-Minio-* or X-Amz-*.
        // Tags have also been extracted, we remove that as well.
        objInfo.UserDefined = cleanMetadata(fi.Metadata.clone());

        // All the parts per object.
        objInfo.Parts = fi.Parts.clone();

        objInfo.StorageClass = fi.objectStorageClass();

        fi.fillRestoreStatus(&mut objInfo);
        objInfo.Checksum = fi.Checksum.clone().unwrap_or_default();
        objInfo.decryptStoredPartsChecksumsWith(target.dec, target.ssecKey);
        objInfo.Inlined = fi.InlineData();
        // Success.
        objInfo
    }

    // metadataValue - the metadata value of key `k`, empty when it is not set.
    fn metadataValue(&self, k: &str) -> String {
        self.Metadata.get(k).cloned().unwrap_or_default()
    }

    // baseObjectInfo - the object info fields that are copied straight from the file info.
    fn baseObjectInfo(&self, bucket: &str, object: &str, versioned: bool) -> ObjectInfo {
        let fi = self;
        let mut versionID = fi.VersionID.clone();
        if versioned && versionID == "" {
            versionID = nullVersionID.to_string();
        }

        ObjectInfo {
            IsDir: HasSuffix(object, SlashSeparator),
            Bucket: bucket.to_string(),
            Name: object.to_string(),
            ParityBlocks: fi.Erasure.ParityBlocks as i32,
            DataBlocks: fi.Erasure.DataBlocks as i32,
            VersionID: versionID,
            IsLatest: fi.IsLatest,
            DeleteMarker: fi.Deleted,
            Size: fi.Size,
            ModTime: fi.ModTime.clone(),
            Legacy: fi.XLV1,
            ContentType: fi.metadataValue("content-type"),
            ContentEncoding: fi.metadataValue("content-encoding"),
            NumVersions: fi.NumVersions as i32,
            SuccessorModTime: fi.SuccessorModTime.clone(),
            CacheControl: fi.metadataValue("cache-control"),
            ..Default::default()
        }
    }

    // fillReplicationInfo - adds the replication and version purge status to the object info.
    fn fillReplicationInfo(&self, objInfo: &mut ObjectInfo) {
        let fi = self;
        objInfo.ReplicationStatusInternal = fi.ReplicationState.ReplicationStatusInternal.clone();
        objInfo.VersionPurgeStatusInternal = fi.ReplicationState.VersionPurgeStatusInternal.clone();
        objInfo.ReplicationStatus = fi.ReplicationStatus();
        // overlay x-amx-replication-status if present for replicas
        if objInfo.ReplicationStatus.Empty()
            && let Some(st) = fi.Metadata.get(xhttp::AmzBucketReplicationStatus)
            && *st == replication::Replica.to_string() {
                objInfo.ReplicationStatus = replication::StatusType(st.clone());
            }
        objInfo.VersionPurgeStatus = fi.VersionPurgeStatus();
    }

    // fillRestoreStatus - set restore status for transitioned object
    fn fillRestoreStatus(&self, objInfo: &mut ObjectInfo) {
        if let Some(restoreHdr) = self.Metadata.get(xhttp::AmzRestore)
            && let Ok(restoreStatus) = parseRestoreObjStatus(restoreHdr) {
                objInfo.RestoreOngoing = restoreStatus.Ongoing();
                objInfo.RestoreExpires = restoreStatus.Expiry().0;
            }
    }

    // objectStorageClass - the storage class: the transition tier, else the stored one, else the default.
    fn objectStorageClass(&self) -> String {
        if self.TransitionTier != "" {
            self.TransitionTier.clone()
        } else if let Some(sc) = self.Metadata.get(xhttp::AmzStorageClass) {
            sc.clone()
        } else {
            globalSrvDefaultStorageClass.to_string()
        }
    }

    // TransitionInfoEquals returns true if transition related information are equal, false otherwise.
    pub fn TransitionInfoEquals(&self, ofi: &FileInfo) -> bool {
        if self.TransitionStatus != ofi.TransitionStatus ||
            self.TransitionTier != ofi.TransitionTier ||
            self.TransitionedObjName != ofi.TransitionedObjName ||
            self.TransitionVersionID != ofi.TransitionVersionID {
            return false;
        }
        true
    }

    // MetadataEquals returns true if FileInfos Metadata maps are equal, false otherwise.
    pub fn MetadataEquals(&self, ofi: &FileInfo) -> bool {
        if self.Metadata.len() != ofi.Metadata.len() {
            return false;
        }
        for (k, v) in self.Metadata.iter() {
            match ofi.Metadata.get(k) {
                Some(ov) if ov == v => {}
                _ => return false,
            }
        }
        true
    }

    // ReplicationInfoEquals returns true if server-side replication related fields are equal, false otherwise.
    pub fn ReplicationInfoEquals(&self, ofi: &FileInfo) -> bool {
        if self.MarkDeleted != ofi.MarkDeleted ||
            !self.ReplicationState.Equal(&ofi.ReplicationState) {
            return false;
        }
        true
    }
}

impl ErasureInfo {
    // GetChecksumInfo - get checksum of a part.
    pub fn GetChecksumInfo(&self, partNumber: i64) -> ChecksumInfo {
        for sum in self.Checksums.iter() {
            if sum.PartNumber as i64 == partNumber {
                // Return the checksum
                return sum.clone();
            }
        }
        ChecksumInfo { Algorithm: DefaultBitrotAlgorithm, ..Default::default() }
    }

    // ShardFileSize - returns final erasure size from original size.
    pub fn ShardFileSize(&self, totalLength: i64) -> i64 {
        if totalLength == 0 {
            return 0;
        }
        if totalLength == -1 {
            return -1;
        }
        // ErasureInfo can arrive zero-valued from an untrusted internode payload:
        // CheckParts and VerifyFile hand a wire-supplied FileInfo straight here.
        // A zero BlockSize would panic with an integer divide-by-zero, and
        // CheckParts evaluates this inside xioutil.WithDeadline - a bare goroutine
        // whose panic no recover() can reach, taking the whole process down.
        if self.BlockSize <= 0 || self.DataBlocks <= 0 {
            return 0;
        }
        let numShards = totalLength / self.BlockSize;
        let lastBlockSize = totalLength % self.BlockSize;
        let lastShardSize = ceilFrac(lastBlockSize, self.DataBlocks as i64);
        numShards * self.ShardSize() + lastShardSize
    }

    // ShardSize - returns actual shared size from erasure blockSize.
    pub fn ShardSize(&self) -> i64 {
        ceilFrac(self.BlockSize, self.DataBlocks as i64)
    }
}

impl FileInfo {
    // SetTierFreeVersionID sets free-version's versionID. This method is used by
    // object layer to pass down a versionID to set for a free-version that may be
    // created.
    pub fn SetTierFreeVersionID(&mut self, versionID: &str) {
        self.Metadata.insert(format!("{}{}", ReservedMetadataPrefixLower, tierFVID), versionID.to_string());
    }

    // TierFreeVersionID returns the free-version's version id.
    pub fn TierFreeVersionID(&self) -> String {
        self.Metadata.get(&format!("{}{}", ReservedMetadataPrefixLower, tierFVID)).cloned().unwrap_or_default()
    }

    // SetTierFreeVersion sets fi as a free-version. This method is used by
    // lower layers to indicate a free-version.
    pub fn SetTierFreeVersion(&mut self) {
        self.Metadata.insert(format!("{}{}", ReservedMetadataPrefixLower, tierFVMarker), String::new());
    }

    // SetSkipTierFreeVersion indicates to skip adding a tier free version id.
    // Note: Used only when expiring tiered objects and the remote content has
    // already been scheduled for deletion
    pub fn SetSkipTierFreeVersion(&mut self) {
        self.Metadata.insert(format!("{}{}", ReservedMetadataPrefixLower, tierSkipFVID), String::new());
    }

    // SkipTierFreeVersion returns true if set, false otherwise.
    // See SetSkipTierVersion for its purpose.
    pub fn SkipTierFreeVersion(&self) -> bool {
        self.Metadata.contains_key(&format!("{}{}", ReservedMetadataPrefixLower, tierSkipFVID))
    }

    // TierFreeVersion returns true if version is a free-version.
    pub fn TierFreeVersion(&self) -> bool {
        self.Metadata.contains_key(&format!("{}{}", ReservedMetadataPrefixLower, tierFVMarker))
    }

    // IsRestoreObjReq returns true if fi corresponds to a RestoreObject request.
    pub fn IsRestoreObjReq(&self) -> bool {
        if let Some(restoreHdr) = self.Metadata.get(xhttp::AmzRestore)
            && let Ok(restoreStatus) = parseRestoreObjStatus(restoreHdr)
                && !restoreStatus.Ongoing() {
                    return true;
                }
        false
    }

    // VersionPurgeStatus returns overall version purge status for this object version across targets
    pub fn VersionPurgeStatus(&self) -> VersionPurgeStatusType {
        self.ReplicationState.CompositeVersionPurgeStatus()
    }

    // ReplicationStatus returns overall version replication status for this object version across targets
    pub fn ReplicationStatus(&self) -> replication::StatusType {
        self.ReplicationState.CompositeReplicationStatus()
    }

    // DeleteMarkerReplicationStatus returns overall replication status for this delete marker version across targets
    pub fn DeleteMarkerReplicationStatus(&self) -> replication::StatusType {
        if self.Deleted {
            return self.ReplicationState.CompositeReplicationStatus();
        }
        replication::StatusType(String::new())
    }
}

impl FileInfo {
    // SetHealing marks object (version) as being healed.
    // Note: this is to be used only from healObject
    pub fn SetHealing(&mut self) {
        self.Metadata.insert(xSrvHealing.clone(), "true".to_string());
    }

    // Healing returns true if object is being healed (i.e fi is being passed down
    // from healObject)
    pub fn Healing(&self) -> bool {
        self.Metadata.contains_key(&*xSrvHealing)
    }

    // SetDataMov marks object (version) as being currently
    // in movement, such as decommissioning or rebalance.
    pub fn SetDataMov(&mut self) {
        self.Metadata.insert(xSrvDataMov.clone(), "true".to_string());
    }

    // DataMov returns true if object is being in movement
    pub fn DataMov(&self) -> bool {
        self.Metadata.contains_key(&*xSrvDataMov)
    }
}

impl FileInfo {
    // IsRemote returns true if this object version's contents are in its remote
    // tier.
    pub fn IsRemote(&self) -> bool {
        if self.TransitionStatus != lifecycle::TransitionComplete {
            return false;
        }
        !isRestoredObjectOnDisk(&self.Metadata)
    }
}

impl FileInfo {
    // deleteAllTierRefuses: see tierRefusesDeleteAll.
    pub fn deleteAllTierRefuses(&self) -> bool {
        tierRefusesDeleteAll(self.TierFreeVersion(), &self.TransitionStatus, &self.TransitionTier, &self.TransitionedObjName)
    }
}

// tierRefusesDeleteAll reports whether a version with these transition
// fields makes the purge refuse its key: any version that is not a free
// version and is transitioned, being transitioned, or restored. A free
// version only records a remote object for the tier cleanup.
pub fn tierRefusesDeleteAll(isFreeVersion: bool, status: &str, tier: &str, remote: &str) -> bool {
    !isFreeVersion && (status != "" || tier != "" || remote != "")
}

