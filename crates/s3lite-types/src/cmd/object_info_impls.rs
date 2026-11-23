//! Inherent impl blocks of `FileInfo`/`ErasureInfo`/`ObjectInfo`/`ReplicateObjectInfo`/`MultipartInfo` that lived in other stems of
//! `cmd` (erasure_metadata, erasure_healing, bucket_lifecycle, bucket_replication_utils, object_api_utils, encryption_v1): an inherent
//! impl must sit in the crate of its type (W3 phase 2). The stems they came from keep only what needs services or globals.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::erasure_metadata_impls::tier_refuses_delete_all;
use crate::cmd::meta_decrypter::MetaDecrypter;
use crate::cmd::object_api_datatypes::{MultipartInfo, ObjectInfo, ReplicateObjectInfo};
use crate::cmd::subsys_log::enc_log_if;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use crate::reloc::api_errors::TamperError;
use crate::reloc::ilm::is_restored_object_on_disk;
use crate::reloc::misc::{COMPRESSION_ALGORITHM_V1, COMPRESSION_ALGORITHM_V2, kms_key_id_from_metadata};
use crate::reloc::replication::{
    REPLICATION_RESET, REPL_STATUS_REGEX, ReplicationState, replication_statuses_map,
    version_purge_statuses_map,
};
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_sio as sio;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication;
use crate::internal::crypto;
use crate::internal::hash;

impl ObjectInfo {
    // ToLifecycleOpts returns lifecycle.ObjectOpts value for oi.
    pub fn to_lifecycle_opts(&self) -> lifecycle::ObjectOpts {
        let object_info = self;
        // A time that was never set is Go's zero time.Time (the default Time), which is what the lifecycle package
        // tests with IsZero. ObjectInfo.RestoreExpires is unset for every object that was not restored from a tier
        // and the latest version has no SuccessorModTime. Read as real times (when the default was the unix
        // epoch), an unset RestoreExpires made Lifecycle.eval emit
        // DeleteRestored(Version)Action for every version, whatever the rules said (DOS-83: the scanner emptied
        // buckets that had a lifecycle configuration).
        lifecycle::ObjectOpts {
            name: object_info.name.clone(),
            user_tags: object_info.user_tags.clone(),
            version_id: object_info.version_id.clone(),
            mod_time: object_info.mod_time,
            size: object_info.size,
            is_latest: object_info.is_latest,
            num_versions: object_info.num_versions as isize,
            delete_marker: object_info.delete_marker,
            successor_mod_time: object_info.successor_mod_time,
            restore_ongoing: object_info.restore_ongoing,
            restore_expires: object_info.restore_expires,
            transition_status: object_info.transitioned_object.status.clone(),
            user_defined: object_info.user_defined.clone(),
            version_purge_status: object_info.version_purge_status.clone(),
            replication_status: object_info.replication_status.clone(),
            ..Default::default()
        }
    }
}

impl ObjectInfo {
    // IsRemote returns true if this object version's contents are in its remote
    // tier.
    pub fn is_remote(&self) -> bool {
        if self.transitioned_object.status != lifecycle::TRANSITION_COMPLETE {
            return false;
        }
        !is_restored_object_on_disk(&self.user_defined)
    }
}

impl ObjectInfo {
    /// ReplicationState - returns replication state using other internal replication metadata in ObjectInfo
    pub fn replication_state(&self) -> ReplicationState {
        let mut rs = ReplicationState {
            replication_status_internal: self.replication_status_internal.clone(),
            version_purge_status_internal: self.version_purge_status_internal.clone(),
            replicate_decision_str: self.replication_decision.clone(),
            targets: HashMap::new(),
            purge_targets: HashMap::new(),
            reset_statuses_map: HashMap::new(),
            ..Default::default()
        };
        rs.targets = replication_statuses_map(&self.replication_status_internal);
        rs.purge_targets = version_purge_statuses_map(&self.version_purge_status_internal);
        let reset_prefix = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET);
        let reset_arn_prefix = format!("{}-", reset_prefix);
        for (key, value) in self.user_defined.iter() {
            if key.starts_with(&reset_prefix) {
                let arn = key.strip_prefix(reset_arn_prefix.as_str()).unwrap_or(key.as_str()).to_string();
                rs.reset_statuses_map.insert(arn, value.clone());
            }
        }
        rs
    }
}

impl ObjectInfo {
    /// TargetReplicationStatus - returns replication status of a target
    pub fn target_replication_status(&self, arn: &str) -> replication::StatusType {
        target_replication_status_of(&self.replication_status_internal, arn)
    }
}

impl ReplicateObjectInfo {
    /// TargetReplicationStatus - returns replication status of a target
    pub fn target_replication_status(&self, arn: &str) -> replication::StatusType {
        target_replication_status_of(&self.replication_status_internal, arn)
    }
}

// The status the internal replication status text (`arn1=COMPLETED;arn2=FAILED;`) records for the target `arn`, empty when
// the target is not in it.
fn target_replication_status_of(replication_status_internal: &str, arn: &str) -> replication::StatusType {
    REPL_STATUS_REGEX
        .captures_iter(replication_status_internal)
        .find(|target| &target[1] == arn)
        .map(|target| replication::StatusType(target[2].to_string()))
        .unwrap_or_default()
}

impl ObjectInfo {
    // IsCompressed returns true if the object is marked as compressed.
    pub fn is_compressed(&self) -> bool {
        self.user_defined.contains_key(&format!("{}compression", RESERVED_METADATA_PREFIX))
    }

    // IsCompressedOK returns whether the object is compressed and can be decompressed.
    pub fn is_compressed_ok(&self) -> Result<bool> {
        let Some(scheme) = self.user_defined.get(&format!("{}compression", RESERVED_METADATA_PREFIX)) else {
            return Ok(false);
        };
        if scheme == COMPRESSION_ALGORITHM_V1 || scheme == COMPRESSION_ALGORITHM_V2 {
            return Ok(true);
        }
        // returns (true, error) in Go
        Err(anyhow::anyhow!("unknown compression scheme: {}", scheme))
    }

    // storedActualSizeValue - the actual size recorded in the metadata, empty when there is none.
    fn stored_actual_size_value(&self) -> String {
        self.user_defined
            .get(&format!("{}actual-size", RESERVED_METADATA_PREFIX))
            .cloned()
            .unwrap_or_default()
    }

    // compressedActualSize - the actual size of a compressed object.
    fn compressed_actual_size(&self) -> Result<i64> {
        let size_str = self.stored_actual_size_value();
        if size_str != "" {
            return size_str
                .parse::<i64>()
                .map_err(|_| anyhow::Error::new(RequestError::InvalidDecompressedSize));
        }
        let mut actual_size: i64 = 0;
        for part in self.parts.iter() {
            actual_size += part.actual_size;
        }
        if actual_size == 0 && self.size != 0 {
            return Err(anyhow::Error::new(RequestError::InvalidDecompressedSize));
        }
        Ok(actual_size)
    }

    // encryptedActualSize - the actual size of an encrypted object.
    fn encrypted_actual_size(&self) -> Result<i64> {
        let size_str = self.stored_actual_size_value();
        if size_str != "" {
            return size_str
                .parse::<i64>()
                .map_err(|_| anyhow::Error::new(TamperError::ObjectTampered));
        }
        let (actual_size, derr) = self.decrypted_size();
        if let Some(error) = derr {
            return Err(error);
        }
        if actual_size == 0 && self.size != 0 {
            return Err(anyhow::Error::new(TamperError::ObjectTampered));
        }
        Ok(actual_size)
    }

    // GetActualSize - returns the actual size of the stored object
    pub fn get_actual_size(&self) -> Result<i64> {
        if let Some(actual_size) = self.actual_size {
            return Ok(actual_size);
        }
        if self.is_compressed() {
            return self.compressed_actual_size();
        }
        if let (_, true) = crypto::is_encrypted(&self.user_defined) {
            return self.encrypted_actual_size();
        }
        Ok(self.size)
    }
}

impl ObjectInfo {
    // isMultipart returns true if the current object is
    // uploaded by the user using multipart mechanism:
    // initiate new multipart, upload part, complete upload
    pub fn is_multipart(&self) -> bool {
        let object_info = self;
        let (_, encrypted) = crypto::is_encrypted(&object_info.user_defined);
        if encrypted && object_info.decrypted_parts_size().is_none() {
            return false;
        }

        // Further check if this object is uploaded using multipart mechanism
        // by the user and it is not about Erasure internally splitting the
        // object into parts in PutObject()
        object_info.e_tag.len() != 32
    }

    // decryptedPartsSize - the size of the decrypted parts of an encrypted multipart object; `None` when the metadata does
    // not mark the object as encrypted multipart or a part size is not a valid encrypted size.
    fn decrypted_parts_size(&self) -> Option<i64> {
        if !crypto::is_multi_part(&self.user_defined) {
            return None;
        }
        self.parts.iter().try_fold(0i64, |total, part| {
            let part_size = sio::decrypted_size(part.size as u64).ok()?;
            Some(total + part_size as i64)
        })
    }
}

impl MultipartInfo {
}

impl ObjectInfo {
    // KMSKeyID returns in AWS compatible KMS KeyID() format.
    pub fn kms_key_id(&self) -> String {
        kms_key_id_from_metadata(&self.user_defined)
    }
}

impl ObjectInfo {
    // deleteAllTierRefuses: see tierRefusesDeleteAll.
    pub fn delete_all_tier_refuses(&self) -> bool {
        let transitioned = &self.transitioned_object;
        tier_refuses_delete_all(transitioned.free_version, &transitioned.status, &transitioned.tier, &transitioned.name)
    }
}


impl ObjectInfo {
    // DecryptedSize returns the size of the object after decryption in bytes.
    // It returns an error if the object is not encrypted or marked as encrypted
    // but has an invalid size.
    pub fn decrypted_size(&self) -> (i64, Option<Error>) {
        let object_info = self;
        let (_, ok) = crypto::is_encrypted(&object_info.user_defined);
        if !ok {
            return (-1, Some(anyhow!("Cannot compute decrypted size of an unencrypted object")));
        }

        match object_info.decrypted_parts_size() {
            Some(size) if object_info.is_multipart() => (size, None),
            _ => match sio::decrypted_size(object_info.size as u64) {
                Ok(size) => (size as i64, None),
                Err(_) => (0, Some(anyhow::Error::new(TamperError::ObjectTampered))), // assign correct error type
            },
        }
    }
}

impl ObjectInfo {
    // decryptStoredPartsChecksumsWith decrypts the object checksum through `dec` when the object is encrypted, then saves
    // the part checksum values on the parts. A decrypter that opens nothing leaves an encrypted object's checksum sealed.
    // An SSE-C object cannot be opened without the customer key, which this path does not hold: its sealed `Checksum`
    // stays on the object (no doomed unseal, no log line) and `decryptPartsChecksums(headers)` of the request path
    // fills the parts later.
    pub(crate) fn decrypt_stored_parts_checksums_with(&mut self, dec: &dyn MetaDecrypter) {
        let object_info = self;
        let mut data = object_info.checksum.clone();
        if data.len() == 0 {
            return;
        }
        let (_, encrypted) = crypto::is_encrypted(&object_info.user_defined);
        if encrypted && crypto::Type::is_encrypted(&crypto::SSEC, &object_info.user_defined) {
            return;
        }
        if encrypted {
            if !dec.decrypts() {
                return;
            }
            data = match dec.decrypt_object_meta(object_info, &[], "object-checksum", data) {
                Ok(data) => data,
                Err(error) => {
                    log_checksum_decrypt_error(error);
                    return;
                }
            };
        }
        let cs = hash::read_part_check_sums(&data);
        if cs.len() == object_info.parts.len() {
            for i in 0..object_info.parts.len() {
                object_info.parts[i].checksums = cs[i].clone();
            }
        }
    }
}

// logChecksumDecryptError - logs why the object checksum could not be opened, a mismatching
// secret key is the caller's mistake and not logged.
fn log_checksum_decrypt_error(err: Error) {
    if !s3lite_errkit::has(&err, &crypto::SseError::SecretKeyMismatch) {
        enc_log_if(&GLOBAL_CONTEXT, err, &[]);
    }
}
