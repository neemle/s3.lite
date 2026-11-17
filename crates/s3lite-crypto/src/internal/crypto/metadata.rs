//! PORT OF go-src/internal/crypto/metadata.go (174 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use const_format::concatcp;
use s3lite_kernel::domain::kernel::metaprefix::LOGICAL_CANONICAL;

// MetaMultipart indicates that the object has been uploaded
// in multiple parts - via the S3 multipart API.
pub const MetaMultipart: &str = concatcp!(LOGICAL_CANONICAL, "Encrypted-Multipart");

// MetaIV is the random initialization vector (IV) used for
// the s3.lite-internal key derivation.
pub const MetaIV: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Iv");

// MetaAlgorithm is the algorithm used to derive internal keys
// and encrypt the objects.
pub const MetaAlgorithm: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Seal-Algorithm");

// MetaSealedKeySSEC is the sealed object encryption key in case of SSE-C.
pub const MetaSealedKeySSEC: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Sealed-Key");
// MetaSealedKeyS3 is the sealed object encryption key in case of SSE-S3
pub const MetaSealedKeyS3: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-S3-Sealed-Key");
// MetaSealedKeyKMS is the sealed object encryption key in case of SSE-KMS
pub const MetaSealedKeyKMS: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Kms-Sealed-Key");

// MetaKeyID is the KMS master key ID used to generate/encrypt the data
// encryption key (DEK).
pub const MetaKeyID: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-S3-Kms-Key-Id");
// MetaDataEncryptionKey is the sealed data encryption key (DEK) received from
// the KMS.
pub const MetaDataEncryptionKey: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-S3-Kms-Sealed-Key");

// MetaSsecCRC is the encrypted checksum of the SSE-C encrypted object.
pub const MetaSsecCRC: &str = "X-Minio-Replication-Ssec-Crc";

// MetaContext is the KMS context provided by a client when encrypting an
// object with SSE-KMS. A client may not send a context in which case the
// MetaContext will not be present.
// MetaContext only contains the bucket/object name if the client explicitly
// added it. However, when decrypting an object the bucket/object name must
// be part of the object. Therefore, the bucket/object name must be added
// to the context, if not present, whenever a decryption is performed.
pub const MetaContext: &str = concatcp!(LOGICAL_CANONICAL, "Server-Side-Encryption-Context");

// ARNPrefix prefix for "arn:aws:kms"
pub const ARNPrefix: &str = "arn:aws:kms:";

// IsMultiPart returns true if the object metadata indicates
// that it was uploaded using some form of server-side-encryption
// and the S3 multipart API.
pub fn IsMultiPart(metadata: &HashMap<String, String>) -> bool {
    if metadata.contains_key(MetaMultipart) {
        return true;
    }
    false
}

// RemoveSensitiveEntries removes confidential encryption
// information - e.g. the SSE-C key - from the metadata map.
// It has the same semantics as RemoveSensitiveHeaders.
pub fn RemoveSensitiveEntries(metadata: &mut HashMap<String, String>) {
    // The functions is tested in TestRemoveSensitiveHeaders for compatibility reasons
    metadata.remove(xhttp::AmzServerSideEncryptionCustomerKey);
    metadata.remove(xhttp::AmzServerSideEncryptionCopyCustomerKey);
    metadata.remove(xhttp::AmzMetaUnencryptedContentLength);
    metadata.remove(xhttp::AmzMetaUnencryptedContentMD5);
}

// RemoveSSEHeaders removes all crypto-specific SSE
// header entries from the metadata map.
pub fn RemoveSSEHeaders(metadata: &mut HashMap<String, String>) {
    metadata.remove(xhttp::AmzServerSideEncryption);
    metadata.remove(xhttp::AmzServerSideEncryptionKmsID);
    metadata.remove(xhttp::AmzServerSideEncryptionKmsContext);
    metadata.remove(xhttp::AmzServerSideEncryptionCustomerAlgorithm);
    metadata.remove(xhttp::AmzServerSideEncryptionCustomerKey);
    metadata.remove(xhttp::AmzServerSideEncryptionCustomerKeyMD5);
    metadata.remove(xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm);
    metadata.remove(xhttp::AmzServerSideEncryptionCopyCustomerKey);
    metadata.remove(xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5);
}

// RemoveInternalEntries removes all crypto-specific internal
// metadata entries from the metadata map.
pub fn RemoveInternalEntries(metadata: &mut HashMap<String, String>) {
    metadata.remove(MetaMultipart);
    metadata.remove(MetaAlgorithm);
    metadata.remove(MetaIV);
    metadata.remove(MetaSealedKeySSEC);
    metadata.remove(MetaSealedKeyS3);
    metadata.remove(MetaSealedKeyKMS);
    metadata.remove(MetaKeyID);
    metadata.remove(MetaDataEncryptionKey);
    metadata.remove(MetaSsecCRC);
}

// IsSourceEncrypted returns true if the source is encrypted
pub fn IsSourceEncrypted(metadata: &HashMap<String, String>) -> bool {
    if metadata.contains_key(xhttp::AmzServerSideEncryptionCustomerAlgorithm) {
        return true;
    }
    if metadata.contains_key(xhttp::AmzServerSideEncryption) {
        return true;
    }
    false
}

// IsEncrypted returns true if the object metadata indicates
// that it was uploaded using some form of server-side-encryption.
//
// IsEncrypted only checks whether the metadata contains at least
// one entry indicating SSE-C or SSE-S3.
pub fn IsEncrypted(metadata: &HashMap<String, String>) -> (Option<&'static dyn Type>, bool) {
    if S3KMS.IsEncrypted(metadata) {
        return (Some(&S3KMS), true);
    }
    if S3.IsEncrypted(metadata) {
        return (Some(&S3), true);
    }
    if SSEC.IsEncrypted(metadata) {
        return (Some(&SSEC), true);
    }
    if IsMultiPart(metadata) {
        return (None, true);
    }
    if metadata.contains_key(MetaIV) {
        return (None, true);
    }
    if metadata.contains_key(MetaAlgorithm) {
        return (None, true);
    }
    if metadata.contains_key(MetaKeyID) {
        return (None, true);
    }
    if metadata.contains_key(MetaDataEncryptionKey) {
        return (None, true);
    }
    if metadata.contains_key(MetaContext) {
        return (None, true);
    }
    (None, false)
}

// CreateMultipartMetadata adds the multipart flag entry to metadata
// and returns modified metadata. It allocates a new metadata map if
// metadata is nil.
pub fn CreateMultipartMetadata(metadata: Option<HashMap<String, String>>) -> HashMap<String, String> {
    match metadata {
        None => {
            let mut m = HashMap::new();
            m.insert(MetaMultipart.to_string(), "".to_string());
            m
        }
        Some(mut metadata) => {
            metadata.insert(MetaMultipart.to_string(), "".to_string());
            metadata
        }
    }
}

// IsETagSealed returns true if the etag seems to be encrypted.
pub fn IsETagSealed(etag: &[u8]) -> bool {
    etag.len() > 16
}
