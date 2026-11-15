//! Small helpers and constants that the moved type stems used to take from handler stems of `cmd` (W3 phase 2): the URL
//! scheme helper, the erasure block size, the zip-archive metadata keys, the link-error test and the string-map form of
//! the internal replication state. The stems they came from re-export them.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::reloc::erasure::getInternalReplicationState;
use crate::reloc::replication::ReplicationState;
use crate::reloc::reserved::ReservedMetadataPrefixLower;
use s3lite_kernel::domain::kernel::units;
use s3lite_crypto::internal::crypto;
use s3lite_config::internal::config::storageclass;
use s3lite_http::internal::http as xhttp;
use const_format::concatcp;
use crate::reloc::erasure::VersionPurgeStatusKey;

pub const httpScheme: &str = "http";
pub const httpsScheme: &str = "https";

// returns "https" if the tls boolean is true, "http" otherwise.
pub fn getURLScheme(tls: bool) -> String {
    if tls {
        return httpsScheme.to_string();
    }
    httpScheme.to_string()
}

// Block size used in erasure coding version 2.
pub const blockSizeV2: i64 = 1 * units::MIB;

pub const archiveTypeEnc: &str = "zip-enc";
pub const archiveTypeMetadataKey: &str = const_format::concatcp!(ReservedMetadataPrefixLower, "archive-type"); // "x-minio-internal-archive-type"
pub const archiveInfoMetadataKey: &str = const_format::concatcp!(ReservedMetadataPrefixLower, "archive-info"); // "x-minio-internal-archive-info"

/// The failure of a rename. It stays a type of its own (not a bare `io::Error`) because the classification of a failed
/// open or stat (`asPathErr`) must not treat a missing rename source like a missing path component.
#[derive(Debug, thiserror::Error)]
#[error("rename {from} {to}: {source}")]
pub struct RenameError {
    pub from: String,
    pub to: String,
    #[source]
    pub source: std::io::Error,
}

// isLinkError reports whether err is (or wraps) a RenameError, the error of a rename (or link / symlink).
pub fn isLinkError(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<RenameError>())
}

// GetInternalReplicationState is a wrapper method to fetch internal replication state from the map m
pub fn GetInternalReplicationState(m: &HashMap<String, Vec<u8>>) -> ReplicationState {
    let mut m1: HashMap<String, String> = HashMap::with_capacity(m.len());
    for (k, v) in m.iter() {
        m1.insert(k.clone(), String::from_utf8_lossy(v).to_string());
    }
    getInternalReplicationState(&m1)
}
// kmsKeyIDFromMetadata returns any AWS S3 KMS key ID in the
// metadata, if any. It returns an empty ID if no key ID is
// present.
pub fn kmsKeyIDFromMetadata(metadata: &HashMap<String, String>) -> String {
    const ARNPrefix: &str = crypto::ARNPrefix;
    if metadata.len() == 0 {
        return String::new();
    }
    let kmsID = match metadata.get(crypto::MetaKeyID) {
        Some(v) => v,
        None => return String::new(),
    };
    if kmsID.starts_with(ARNPrefix) {
        return kmsID.clone();
    }
    format!("{}{}", ARNPrefix, kmsID)
}

// Extracts etag value from the metadata.
pub fn extractETag(metadata: &HashMap<String, String>) -> String {
    let etag = match metadata.get("etag") {
        Some(etag) => etag.clone(),
        None => {
            // md5Sum tag is kept for backward compatibility.
            metadata.get("md5Sum").cloned().unwrap_or_default()
        }
    };
    // Success.
    etag
}

// cleanMetadataKeys takes keyNames to be filtered
// and returns a new map with all the entries with keyNames removed.
pub fn cleanMetadataKeys(metadata: HashMap<String, String>, keyNames: &[&str]) -> HashMap<String, String> {
    let mut newMeta: HashMap<String, String> = HashMap::with_capacity(metadata.len());
    for (k, v) in metadata.into_iter() {
        if keyNames.contains(&k.as_str()) {
            continue;
        }
        newMeta.insert(k, v);
    }
    newMeta
}

// Filter X-Amz-Storage-Class field only if it is set to STANDARD.
// This is done since AWS S3 doesn't return STANDARD Storage class as response header.
pub fn removeStandardStorageClass(mut metadata: HashMap<String, String>) -> HashMap<String, String> {
    if metadata.get(xhttp::AmzStorageClass).map(|s| s.as_str()).unwrap_or("") == storageclass::STANDARD {
        metadata.remove(xhttp::AmzStorageClass);
    }
    metadata
}

// Clean unwanted fields from metadata.
pub fn cleanMetadata(metadata: HashMap<String, String>) -> HashMap<String, String> {
    // Remove STANDARD StorageClass
    let metadata = removeStandardStorageClass(metadata);
    // Clean meta etag keys 'md5Sum', 'etag', "expires", "x-amz-tagging".
    cleanMetadataKeys(
        metadata,
        &["md5Sum", "etag", "expires", xhttp::AmzObjectTagging, "last-modified", VersionPurgeStatusKey, rollbackIDKey],
    )
}

// Keep metadata written by pre-release builds out of public object metadata.
pub const rollbackIDKey: &str = concatcp!(ReservedMetadataPrefixLower, "rollback-id");

pub const compressionAlgorithmV1: &str = "golang/snappy/LZ77";
pub const compressionAlgorithmV2: &str = "klauspost/compress/s2";

pub const globalSrvDefaultStorageClass: &str = "STANDARD";

// mustGetUUIDBytes - get a random UUID as 16 bytes unencoded.
pub fn mustGetUUIDBytes() -> Vec<u8> {
    let u = uuid::Uuid::new_v4();
    u.as_bytes().to_vec()
}

// mustGetUUID - get a random UUID.
pub fn mustGetUUID() -> String {
    // uuid.NewRandom() cannot fail here; logger.CriticalIf(GlobalContext, err) not needed.
    let u = uuid::Uuid::new_v4();

    u.to_string()
}

// Buckets meta prefix.
pub const bucketMetaPrefix: &str = "buckets";

// ---- meta-bucket layout names (moved from cmd::object_api_utils / config / data_usage / globals / storage_rest_client:
// the local drive creates these volumes and the engine addresses them) ----

// Multipart meta prefix.
pub const mpartMetaPrefix: &str = "multipart";
// s3.lite Multipart meta prefix.
pub const sysMetaMultipartBucket: &str = concatcp!(s3lite_kernel::domain::kernel::objnames::sysMetaBucket, "/", mpartMetaPrefix);
// s3.lite tmp meta prefix.
pub const sysMetaTmpBucket: &str = concatcp!(s3lite_kernel::domain::kernel::objnames::sysMetaBucket, "/tmp");
// s3.lite tmp meta prefix for deleted objects.
pub const sysMetaTmpDeletedBucket: &str = concatcp!(sysMetaTmpBucket, "/.trash");
// Configuration prefix and volume below the meta bucket.
pub const sysConfigPrefix: &str = "config";
pub const sysConfigBucket: &str = concatcp!(s3lite_kernel::domain::kernel::objnames::sysMetaBucket, "/", sysConfigPrefix);
// Data usage volume below the meta bucket.
pub const dataUsageBucket: &str = concatcp!(s3lite_kernel::domain::kernel::objnames::sysMetaBucket, "/", bucketMetaPrefix);
// Disk ID of a drive that has no format yet.
pub const emptyDiskID: &str = "";
// `std::env::consts::OS` spelling of macOS.
pub const globalMacOSName: &str = "macos";
