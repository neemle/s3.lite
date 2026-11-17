//! Inherent impl blocks of `FileInfo`/`ErasureInfo`/`ObjectInfo`/`ReplicateObjectInfo`/`MultipartInfo` that lived in other stems of
//! `cmd` (erasure_metadata, erasure_healing, bucket_lifecycle, bucket_replication_utils, object_api_utils, encryption_v1): an inherent
//! impl must sit in the crate of its type (W3 phase 2). The stems they came from keep only what needs services or globals.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use crate::vendor::net_http as http;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication;
use crate::internal::crypto;
use crate::internal::http as xhttp;
use crate::internal::hash;
use s3lite_kernel::domain::kernel::amztime;

impl ObjectInfo {
    // ToLifecycleOpts returns lifecycle.ObjectOpts value for oi.
    pub fn ToLifecycleOpts(&self) -> lifecycle::ObjectOpts {
        let oi = self;
        // A time that was never set is Go's zero time.Time (the default Time), which is what the lifecycle package
        // tests with IsZero. ObjectInfo.RestoreExpires is unset for every object that was not restored from a tier
        // and the latest version has no SuccessorModTime. Read as real times (when the default was the unix
        // epoch), an unset RestoreExpires made Lifecycle.eval emit
        // DeleteRestored(Version)Action for every version, whatever the rules said (DOS-83: the scanner emptied
        // buckets that had a lifecycle configuration).
        return lifecycle::ObjectOpts {
            Name: oi.Name.clone(),
            UserTags: oi.UserTags.clone(),
            VersionID: oi.VersionID.clone(),
            ModTime: oi.ModTime,
            Size: oi.Size,
            IsLatest: oi.IsLatest,
            NumVersions: oi.NumVersions as isize,
            DeleteMarker: oi.DeleteMarker,
            SuccessorModTime: oi.SuccessorModTime,
            RestoreOngoing: oi.RestoreOngoing,
            RestoreExpires: oi.RestoreExpires,
            TransitionStatus: oi.TransitionedObject.Status.clone(),
            UserDefined: oi.UserDefined.clone(),
            VersionPurgeStatus: oi.VersionPurgeStatus.clone(),
            ReplicationStatus: oi.ReplicationStatus.clone(),
            ..Default::default()
        };
    }
}

impl ObjectInfo {
    // IsRemote returns true if this object version's contents are in its remote
    // tier.
    pub fn IsRemote(&self) -> bool {
        if self.TransitionedObject.Status != lifecycle::TransitionComplete {
            return false;
        }
        return !isRestoredObjectOnDisk(&self.UserDefined);
    }
}

impl ObjectInfo {
    /// ReplicationState - returns replication state using other internal replication metadata in ObjectInfo
    pub fn ReplicationState(&self) -> ReplicationState {
        let mut rs = ReplicationState {
            ReplicationStatusInternal: self.ReplicationStatusInternal.clone(),
            VersionPurgeStatusInternal: self.VersionPurgeStatusInternal.clone(),
            ReplicateDecisionStr: self.replicationDecision.clone(),
            Targets: HashMap::new(),
            PurgeTargets: HashMap::new(),
            ResetStatusesMap: HashMap::new(),
            ..Default::default()
        };
        rs.Targets = replicationStatusesMap(&self.ReplicationStatusInternal);
        rs.PurgeTargets = versionPurgeStatusesMap(&self.VersionPurgeStatusInternal);
        for (k, v) in self.UserDefined.iter() {
            if k.starts_with(&format!("{}{}", ReservedMetadataPrefixLower, ReplicationReset)) {
                let pfx = format!("{}-", format!("{}{}", ReservedMetadataPrefixLower, ReplicationReset));
                let arn = k.strip_prefix(pfx.as_str()).unwrap_or(k.as_str()).to_string();
                rs.ResetStatusesMap.insert(arn, v.clone());
            }
        }
        rs
    }
}

impl ObjectInfo {
    /// TargetReplicationStatus - returns replication status of a target
    pub fn TargetReplicationStatus(&self, arn: &str) -> replication::StatusType {
        let mut status = replication::StatusType::default();
        for repStatMatch in replStatusRegex.captures_iter(&self.ReplicationStatusInternal) {
            if repStatMatch.len() != 3 {
                return status;
            }
            if &repStatMatch[1] == arn {
                return replication::StatusType(repStatMatch[2].to_string());
            }
        }
        status
    }
}

impl ReplicateObjectInfo {
    /// TargetReplicationStatus - returns replication status of a target
    pub fn TargetReplicationStatus(&self, arn: &str) -> replication::StatusType {
        let mut status = replication::StatusType::default();
        for repStatMatch in replStatusRegex.captures_iter(&self.ReplicationStatusInternal) {
            if repStatMatch.len() != 3 {
                return status;
            }
            if &repStatMatch[1] == arn {
                return replication::StatusType(repStatMatch[2].to_string());
            }
        }
        status
    }
}

impl ObjectInfo {
    // IsCompressed returns true if the object is marked as compressed.
    pub fn IsCompressed(&self) -> bool {
        self.UserDefined.contains_key(&format!("{}compression", ReservedMetadataPrefix))
    }

    // IsCompressedOK returns whether the object is compressed and can be decompressed.
    pub fn IsCompressedOK(&self) -> Result<bool> {
        let scheme = match self.UserDefined.get(&format!("{}compression", ReservedMetadataPrefix)) {
            None => return Ok(false),
            Some(scheme) => scheme,
        };
        if scheme == compressionAlgorithmV1 || scheme == compressionAlgorithmV2 {
            return Ok(true);
        }
        // returns (true, error) in Go
        Err(anyhow::anyhow!("unknown compression scheme: {}", scheme))
    }

    // GetActualSize - returns the actual size of the stored object
    pub fn GetActualSize(&self) -> Result<i64> {
        if let Some(actualSize) = self.ActualSize {
            return Ok(actualSize);
        }
        if self.IsCompressed() {
            let sizeStr = self
                .UserDefined
                .get(&format!("{}actual-size", ReservedMetadataPrefix))
                .cloned()
                .unwrap_or_default();
            if sizeStr != "" {
                return match sizeStr.parse::<i64>() {
                    Err(_) => Err(anyhow::Error::new(RequestError::InvalidDecompressedSize)),
                    Ok(size) => Ok(size),
                };
            }
            let mut actualSize: i64 = 0;
            for part in self.Parts.iter() {
                actualSize += part.ActualSize;
            }
            if (actualSize == 0) && (actualSize != self.Size) {
                return Err(anyhow::Error::new(RequestError::InvalidDecompressedSize));
            }
            return Ok(actualSize);
        }
        if let (_, true) = crypto::IsEncrypted(&self.UserDefined) {
            let sizeStr = self
                .UserDefined
                .get(&format!("{}actual-size", ReservedMetadataPrefix))
                .cloned()
                .unwrap_or_default();
            if sizeStr != "" {
                return match sizeStr.parse::<i64>() {
                    Err(_) => Err(anyhow::Error::new(TamperError::ObjectTampered)),
                    Ok(size) => Ok(size),
                };
            }
            let (actualSize, derr) = self.DecryptedSize();
            if let Some(e) = derr {
                return Err(e);
            }
            if (actualSize == 0) && (actualSize != self.Size) {
                return Err(anyhow::Error::new(TamperError::ObjectTampered));
            }
            return Ok(actualSize);
        }
        Ok(self.Size)
    }
}

impl ObjectInfo {
    // isMultipart returns true if the current object is
    // uploaded by the user using multipart mechanism:
    // initiate new multipart, upload part, complete upload
    pub fn isMultipart(&self) -> bool {
        let o = self;
        let (_, encrypted) = crypto::IsEncrypted(&o.UserDefined);
        if encrypted {
            if !crypto::IsMultiPart(&o.UserDefined) {
                return false;
            }
            for part in o.Parts.iter() {
                let r = sio::DecryptedSize(part.Size as u64);
                if r.is_err() {
                    return false;
                }
            }
        }

        // Further check if this object is uploaded using multipart mechanism
        // by the user and it is not about Erasure internally splitting the
        // object into parts in PutObject()
        o.ETag.len() != 32
    }
}

impl MultipartInfo {
    // KMSKeyID returns in AWS compatible KMS KeyID() format.
    pub fn KMSKeyID(&self) -> String {
        kmsKeyIDFromMetadata(&self.UserDefined)
    }
}

impl ObjectInfo {
    // KMSKeyID returns in AWS compatible KMS KeyID() format.
    pub fn KMSKeyID(&self) -> String {
        kmsKeyIDFromMetadata(&self.UserDefined)
    }
}

impl ObjectInfo {
    // deleteAllTierRefuses: see tierRefusesDeleteAll.
    pub fn deleteAllTierRefuses(&self) -> bool {
        let t = &self.TransitionedObject;
        tierRefusesDeleteAll(t.FreeVersion, &t.Status, &t.Tier, &t.Name)
    }
}


impl ObjectInfo {
    // DecryptedSize returns the size of the object after decryption in bytes.
    // It returns an error if the object is not encrypted or marked as encrypted
    // but has an invalid size.
    pub fn DecryptedSize(&self) -> (i64, Option<Error>) {
        let o = self;
        let (_, ok) = crypto::IsEncrypted(&o.UserDefined);
        if !ok {
            return (-1, Some(anyhow!("Cannot compute decrypted size of an unencrypted object")));
        }

        if !o.isMultipart() {
            return match sio::DecryptedSize(o.Size as u64) {
                Ok(size) => (size as i64, None),
                Err(_) => (0, Some(anyhow::Error::new(TamperError::ObjectTampered))), // assign correct error type
            };
        }

        let mut size: i64 = 0;
        for part in o.Parts.iter() {
            let partSize = match sio::DecryptedSize(part.Size as u64) {
                Ok(s) => s,
                Err(_) => return (-1, Some(anyhow::Error::new(TamperError::ObjectTampered))),
            };
            size += partSize as i64;
        }
        (size, None)
    }
}

impl ObjectInfo {
    // decryptStoredPartsChecksums is `decryptPartsChecksums` of the encryption stem for a caller without request
    // headers: no customer key, so an SSE-C object keeps its checksum sealed (see `decryptStoredPartsChecksumsWith`).
    pub fn decryptStoredPartsChecksums(&mut self) {
        self.decryptStoredPartsChecksumsWith(&[]);
    }

    // decryptStoredPartsChecksumsWith decrypts the object checksum through the installed
    // `ServerEnv::decrypt_object_meta` when the object is encrypted, then saves the part checksum values on the parts.
    // `ssecKey` is the SSE-C customer key. An SSE-C object cannot be opened without it: with an empty key the sealed
    // `Checksum` stays on the object (no doomed unseal, no log line) and `decryptPartsChecksums(headers)` of the request
    // path fills the parts later.
    pub fn decryptStoredPartsChecksumsWith(&mut self, ssecKey: &[u8]) {
        let o = self;
        let mut data = o.Checksum.clone();
        if data.len() == 0 {
            return;
        }
        let (_, encrypted) = crypto::IsEncrypted(&o.UserDefined);
        if encrypted && ssecKey.is_empty() && crypto::Type::IsEncrypted(&crypto::SSEC, &o.UserDefined) {
            return;
        }
        if encrypted {
            data = match serverEnv().decrypt_object_meta(o, ssecKey, "object-checksum", data) {
                Ok(d) => d,
                Err(err) => {
                    if !s3lite_errkit::has(&err, &crypto::SseError::SecretKeyMismatch) {
                        encLogIf(&GlobalContext, err, &[]);
                    }
                    return;
                }
            };
        }
        let cs = hash::ReadPartCheckSums(&data);
        if cs.len() == o.Parts.len() {
            for i in 0..o.Parts.len() {
                o.Parts[i].Checksums = cs[i].clone();
            }
        }
    }
}
