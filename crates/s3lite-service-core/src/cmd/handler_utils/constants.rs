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
    xhttp::SRV_REPLICATION_SSE_SEALED_KEY.get().to_string(),
    xhttp::SRV_REPLICATION_SSE_SEAL_ALGORITHM.get().to_string(),
    xhttp::SRV_REPLICATION_SSE_IV.get().to_string(),
    xhttp::SRV_REPLICATION_ENCRYPTED_MULTIPART.get().to_string(),
    xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get().to_string(),
    REPLICATION_SSEC_CHECKSUM_HEADER.get().to_string(),
    // Add more supported headers here.
]);

// mapping of replication headers to internal headers
pub static REPLICATION_TO_INTERNAL_HEADERS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    m.insert(xhttp::SRV_REPLICATION_SSE_SEALED_KEY.get().to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Sealed-Key"));
    m.insert(xhttp::SRV_REPLICATION_SSE_SEAL_ALGORITHM.get().to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Seal-Algorithm"));
    m.insert(xhttp::SRV_REPLICATION_SSE_IV.get().to_string(), format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Iv"));
    m.insert(xhttp::SRV_REPLICATION_ENCRYPTED_MULTIPART.get().to_string(), format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"));
    m.insert(xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get().to_string(), format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"));
    m.insert(REPLICATION_SSEC_CHECKSUM_HEADER.get().to_string(), REPLICATION_SSEC_CHECKSUM_HEADER.get().to_string());
    // Add more supported headers here.
    m
});

// userMetadataKeyPrefixes contains the prefixes of used-defined metadata keys.
// All values stored with a key starting with one of the following prefixes
// must be extracted from the header.
pub static USER_METADATA_KEY_PREFIXES: LazyLock<Vec<String>> = LazyLock::new(|| vec![
    "x-amz-meta-".to_string(),
    xhttp::SRV_USER_META_PREFIX.get().to_string(),
]);
