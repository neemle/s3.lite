//! PORT OF go-src/internal/crypto/metadata.go (174 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use const_format::concatcp;
use s3lite_kernel::domain::kernel::metaprefix::LOGICAL_CANONICAL;

// MetaMultipart indicates that the object has been uploaded
// in multiple parts - via the S3 multipart API.
pub const META_MULTIPART: &str = concatcp!(LOGICAL_CANONICAL, "Encrypted-Multipart");

// MetaIV is the random initialization vector (IV) used for
// the s3.lite-internal key derivation.
pub const META_IV: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Iv");

// MetaAlgorithm is the algorithm used to derive internal keys
// and encrypt the objects.
pub const META_ALGORITHM: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Seal-Algorithm");

// MetaSealedKeySSEC is the sealed object encryption key in case of SSE-C.
pub const META_SEALED_KEY_SSEC: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Sealed-Key");
// MetaSealedKeyS3 is the sealed object encryption key in case of SSE-S3
pub const META_SEALED_KEY_S3: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-S3-Sealed-Key");
// MetaSealedKeyKMS is the sealed object encryption key in case of SSE-KMS
pub const META_SEALED_KEY_KMS: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Kms-Sealed-Key");

// MetaKeyID is the KMS master key ID used to generate/encrypt the data
// encryption key (DEK).
pub const META_KEY_ID: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-S3-Kms-Key-Id");
// MetaDataEncryptionKey is the sealed data encryption key (DEK) received from
// the KMS.
pub const META_DATA_ENCRYPTION_KEY: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-S3-Kms-Sealed-Key");

// MetaSsecCRC is the encrypted checksum of the SSE-C encrypted object.
pub const META_SSEC_CRC: &str = "X-Minio-Replication-Ssec-Crc";

// MetaContext is the KMS context provided by a client when encrypting an
// object with SSE-KMS. A client may not send a context in which case the
// MetaContext will not be present.
// MetaContext only contains the bucket/object name if the client explicitly
// added it. However, when decrypting an object the bucket/object name must
// be part of the object. Therefore, the bucket/object name must be added
// to the context, if not present, whenever a decryption is performed.
pub const META_CONTEXT: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Context");

// ARNPrefix prefix for "arn:aws:kms"
pub const ARN_PREFIX: &str = "arn:aws:kms:";

// IsMultiPart returns true if the object metadata indicates
// that it was uploaded using some form of server-side-encryption
// and the S3 multipart API.
pub fn is_multi_part(metadata: &HashMap<String, String>) -> bool {
    if metadata.contains_key(META_MULTIPART) {
        return true;
    }
    false
}

// RemoveSensitiveEntries removes confidential encryption
// information - e.g. the SSE-C key - from the metadata map.
// It has the same semantics as RemoveSensitiveHeaders.
pub fn remove_sensitive_entries(metadata: &mut HashMap<String, String>) {
    // The functions is tested in TestRemoveSensitiveHeaders for compatibility reasons
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY);
    metadata.remove(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH);
    metadata.remove(xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5);
}

// RemoveSSEHeaders removes all crypto-specific SSE
// header entries from the metadata map.
pub fn remove_sse_headers(metadata: &mut HashMap<String, String>) {
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY);
    metadata.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5);
}

// RemoveInternalEntries removes all crypto-specific internal
// metadata entries from the metadata map.
pub fn remove_internal_entries(metadata: &mut HashMap<String, String>) {
    metadata.remove(META_MULTIPART);
    metadata.remove(META_ALGORITHM);
    metadata.remove(META_IV);
    metadata.remove(META_SEALED_KEY_SSEC);
    metadata.remove(META_SEALED_KEY_S3);
    metadata.remove(META_SEALED_KEY_KMS);
    metadata.remove(META_KEY_ID);
    metadata.remove(META_DATA_ENCRYPTION_KEY);
    metadata.remove(META_SSEC_CRC);
}

// IsSourceEncrypted returns true if the source is encrypted
pub fn is_source_encrypted(metadata: &HashMap<String, String>) -> bool {
    if metadata.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM) {
        return true;
    }
    if metadata.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION) {
        return true;
    }
    false
}

// IsEncrypted returns true if the object metadata indicates
// that it was uploaded using some form of server-side-encryption.
//
// IsEncrypted only checks whether the metadata contains at least
// one entry indicating SSE-C or SSE-S3.
pub fn is_encrypted(metadata: &HashMap<String, String>) -> (Option<&'static dyn Type>, bool) {
    if S3KMS.is_encrypted(metadata) {
        return (Some(&S3KMS), true);
    }
    if S3.is_encrypted(metadata) {
        return (Some(&S3), true);
    }
    if SSEC.is_encrypted(metadata) {
        return (Some(&SSEC), true);
    }
    if is_multi_part(metadata) {
        return (None, true);
    }
    if metadata.contains_key(META_IV) {
        return (None, true);
    }
    if metadata.contains_key(META_ALGORITHM) {
        return (None, true);
    }
    if metadata.contains_key(META_KEY_ID) {
        return (None, true);
    }
    if metadata.contains_key(META_DATA_ENCRYPTION_KEY) {
        return (None, true);
    }
    if metadata.contains_key(META_CONTEXT) {
        return (None, true);
    }
    (None, false)
}

// CreateMultipartMetadata adds the multipart flag entry to metadata
// and returns modified metadata. It allocates a new metadata map if
// metadata is nil.
pub fn create_multipart_metadata(metadata: Option<HashMap<String, String>>) -> HashMap<String, String> {
    match metadata {
        None => {
            let mut map = HashMap::new();
            map.insert(META_MULTIPART.to_string(), String::new());
            map
        }
        Some(mut metadata) => {
            metadata.insert(META_MULTIPART.to_string(), String::new());
            metadata
        }
    }
}

// IsETagSealed returns true if the etag seems to be encrypted.
pub fn is_e_tag_sealed(etag: &[u8]) -> bool {
    etag.len() > 16
}
