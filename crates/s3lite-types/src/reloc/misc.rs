//! Small helpers and constants that the moved type stems used to take from handler stems of `cmd` (W3 phase 2): the URL
//! scheme helper, the erasure block size, the zip-archive metadata keys, the link-error test and the string-map form of
//! the internal replication state. The stems they came from re-export them.
#![warn(unused_must_use)]
use anyhow::anyhow;
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::reloc::erasure::parse_internal_replication_state;
use crate::reloc::replication::ReplicationState;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_kernel::domain::kernel::units;
use s3lite_crypto::internal::crypto;
use s3lite_config::internal::config::storageclass;
use s3lite_http::internal::http as xhttp;
use const_format::concatcp;
use crate::reloc::erasure::VERSION_PURGE_STATUS_KEY;

pub(crate) const HTTP_SCHEME: &str = "http";
pub(crate) const HTTPS_SCHEME: &str = "https";

// returns "https" if the tls boolean is true, "http" otherwise.
pub fn get_url_scheme(tls: bool) -> String {
    if tls {
        return HTTPS_SCHEME.to_string();
    }
    HTTP_SCHEME.to_string()
}

// Block size used in erasure coding version 2.
pub const BLOCK_SIZE_V2: i64 = 1 * units::MIB;

// The failure of a rename. It stays a type of its own (not a bare `io::Error`) because the classification of a failed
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
pub(crate) fn is_link_error(err: &anyhow::Error) -> bool {
    s3lite_errkit::find::<_, RenameError>(err).is_some()
}

// GetInternalReplicationState is a wrapper method to fetch internal replication state from the map m
pub(crate) fn get_internal_replication_state(map: &HashMap<String, Vec<u8>>) -> ReplicationState {
    let mut m1: HashMap<String, String> = HashMap::with_capacity(map.len());
    for (k, value) in map.iter() {
        m1.insert(k.clone(), String::from_utf8_lossy(value).to_string());
    }
    parse_internal_replication_state(&m1)
}
// kmsKeyIDFromMetadata returns any AWS S3 KMS key ID in the
// metadata, if any. It returns an empty ID if no key ID is
// present.
pub fn kms_key_id_from_metadata(metadata: &HashMap<String, String>) -> String {
    const ARN_PREFIX: &str = crypto::ARN_PREFIX;
    if metadata.len() == 0 {
        return String::new();
    }
    let Some(kms_id) = metadata.get(crypto::META_KEY_ID) else {
        return String::new();
    };
    if kms_id.starts_with(ARN_PREFIX) {
        return kms_id.clone();
    }
    format!("{}{}", ARN_PREFIX, kms_id)
}

// Extracts etag value from the metadata.
pub fn extract_e_tag(metadata: &HashMap<String, String>) -> String {
    let etag = metadata
        .get("etag")
        // the md5Sum tag is kept for backward compatibility
        .or_else(|| metadata.get("md5Sum"))
        .cloned()
        .unwrap_or_default();
    // Success.
    etag
}

// cleanMetadataKeys takes keyNames to be filtered
// and returns a new map with all the entries with keyNames removed.
pub fn clean_metadata_keys(metadata: HashMap<String, String>, key_names: &[&str]) -> HashMap<String, String> {
    let mut new_meta: HashMap<String, String> = HashMap::with_capacity(metadata.len());
    for (k, value) in metadata.into_iter() {
        if key_names.contains(&k.as_str()) {
            continue;
        }
        new_meta.insert(k, value);
    }
    new_meta
}

// Filter X-Amz-Storage-Class field only if it is set to STANDARD.
// This is done since AWS S3 doesn't return STANDARD Storage class as response header.
pub fn remove_standard_storage_class(mut metadata: HashMap<String, String>) -> HashMap<String, String> {
    if metadata.get(xhttp::AMZ_STORAGE_CLASS).map(std::string::String::as_str).unwrap_or("") == storageclass::STANDARD {
        metadata.remove(xhttp::AMZ_STORAGE_CLASS);
    }
    metadata
}

// Clean unwanted fields from metadata.
pub fn clean_metadata(metadata: HashMap<String, String>) -> HashMap<String, String> {
    // Remove STANDARD StorageClass
    let metadata = remove_standard_storage_class(metadata);
    // Clean meta etag keys 'md5Sum', 'etag', "expires", "x-amz-tagging".
    clean_metadata_keys(
        metadata,
        &["md5Sum", "etag", "expires", xhttp::AMZ_OBJECT_TAGGING, "last-modified", VERSION_PURGE_STATUS_KEY, ROLLBACK_ID_KEY],
    )
}

// Keep metadata written by pre-release builds out of public object metadata.
pub const ROLLBACK_ID_KEY: &str = concatcp!(RESERVED_METADATA_PREFIX_LOWER, "rollback-id");

pub(crate) const COMPRESSION_ALGORITHM_V1: &str = "golang/snappy/LZ77";
pub const COMPRESSION_ALGORITHM_V2: &str = "klauspost/compress/s2";

pub const GLOBAL_SRV_DEFAULT_STORAGE_CLASS: &str = "STANDARD";

// mustGetUUIDBytes - get a random UUID as 16 bytes unencoded.
pub fn must_get_uuid_bytes() -> Vec<u8> {
    let uuid = uuid::Uuid::new_v4();
    uuid.as_bytes().to_vec()
}

// mustGetUUID - get a random UUID.
pub fn must_get_uuid() -> String {
    // uuid.NewRandom() cannot fail here; logger.CriticalIf(GlobalContext, err) not needed.
    let uuid = uuid::Uuid::new_v4();

    uuid.to_string()
}

// Buckets meta prefix.
pub const BUCKET_META_PREFIX: &str = "buckets";

// ---- meta-bucket layout names (moved from cmd::object_api_utils / config / data_usage / globals / storage_rest_client:
// the local drive creates these volumes and the engine addresses them) ----

// Multipart meta prefix.
pub const MPART_META_PREFIX: &str = "multipart";
// Configuration prefix below the system directory (the volume names derived from the system directory are methods of
// `s3lite_kernel::domain::kernel::sysdirs::SysDirs`).
pub const SYS_CONFIG_PREFIX: &str = "config";
// Disk ID of a drive that has no format yet.
pub const EMPTY_DISK_ID: &str = "";

// TLDR..
// Not used anymore xl.meta captures the right blockSize
// so blockSizeV2 should be used for all future purposes.
// this value is kept here to calculate the max API
// requests based on RAM size for existing content.
pub const BLOCK_SIZE_V1: i64 = 10 * units::MIB;

pub const MAX_OBJECT_LIST: i64 = 1000; // Limit number of objects in a listObjectsResponse/listObjectsVersionsResponse.

pub const MAX_DELETE_LIST: i64 = 1000; // Limit number of objects deleted in a delete call.

pub const MAX_UPLOADS_LIST: i64 = 1000; // Limit number of uploads in a listUploadsResponse.

// s3.lite configuration file (the object under `SYS_CONFIG_PREFIX`).
pub const SYS_CONFIG_FILE: &str = "config.json";
