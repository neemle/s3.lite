use crate::cmd::*;
use crate::internal::http as xhttp;
use std::collections::HashMap;
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use std::sync::LazyLock;

pub const COPY_DIRECTIVE: &str = "COPY";

pub const REPLACE_DIRECTIVE: &str = "REPLACE";

// Supported headers that needs to be extracted.
pub static SUPPORTED_HEADERS: LazyLock<Vec<String>> = LazyLock::new(|| vec![
    "content-type".to_string(),
    "cache-control".to_string(),
    "content-language".to_string(),
    "content-encoding".to_string(),
    "content-disposition".to_string(),
    "x-amz-storage-class".to_string(),
    xhttp::AMZ_STORAGE_CLASS.to_string(),
    xhttp::AMZ_OBJECT_TAGGING.to_string(),
    "expires".to_string(),
    "X-Minio-Replication-Server-Side-Encryption-Sealed-Key".to_string(),
    "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm".to_string(),
    "X-Minio-Replication-Server-Side-Encryption-Iv".to_string(),
    "X-Minio-Replication-Encrypted-Multipart".to_string(),
    "X-Minio-Replication-Actual-Object-Size".to_string(),
    REPLICATION_SSEC_CHECKSUM_HEADER.to_string(),
    // Add more supported headers here.
]);

// mapping of replication headers to internal headers
pub static REPLICATION_TO_INTERNAL_HEADERS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    m.insert("X-Minio-Replication-Server-Side-Encryption-Sealed-Key".to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Sealed-Key"));
    m.insert("X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm".to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Seal-Algorithm"));
    m.insert("X-Minio-Replication-Server-Side-Encryption-Iv".to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Iv"));
    m.insert("X-Minio-Replication-Encrypted-Multipart".to_string(), format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"));
    m.insert("X-Minio-Replication-Actual-Object-Size".to_string(), format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"));
    m.insert(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), REPLICATION_SSEC_CHECKSUM_HEADER.to_string());
    // Add more supported headers here.
    m
});

// userMetadataKeyPrefixes contains the prefixes of used-defined metadata keys.
// All values stored with a key starting with one of the following prefixes
// must be extracted from the header.
pub static USER_METADATA_KEY_PREFIXES: LazyLock<Vec<String>> = LazyLock::new(|| vec![
    "x-amz-meta-".to_string(),
    "x-minio-meta-".to_string(),
]);
