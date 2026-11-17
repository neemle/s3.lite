//! The port the object-info stems use to open sealed object metadata (the part checksums of an encrypted object).
//!
//! `FileInfo::ToObjectInfo` fills the checksums of the parts from the object checksum, which an encrypted object keeps
//! sealed under its object key. The key unsealing needs the KMS of the running server, so the caller hands the stems a
//! [`MetaDecrypter`]: the server's configuration state implements it (`s3lite-services`), and a caller that has no
//! server (or does not read the checksums) passes [`NoDecrypter`], which leaves the checksum sealed.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::ObjectInfo;

/// Opens metadata that was sealed under the object key of an object.
pub trait MetaDecrypter: Send + Sync {
    /// Whether this decrypter can open anything; a decrypter that cannot is skipped without an error.
    fn decrypts(&self) -> bool {
        true
    }
    /// `ObjectInfo::metadataDecrypter`: decrypts `input` (sealed under `base_key`) with the object key of `oi`.
    /// `ssec_key` is the customer key of an SSE-C object (empty for SSE-S3 / SSE-KMS and for a caller that has no key).
    fn decrypt_object_meta(&self, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>>;
}

/// The decrypter of a caller that opens nothing: the checksum of an encrypted object stays sealed.
pub struct NoDecrypter;

impl MetaDecrypter for NoDecrypter {
    fn decrypts(&self) -> bool {
        false
    }

    fn decrypt_object_meta(&self, _oi: &ObjectInfo, _ssec_key: &[u8], _base_key: &str, _input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("no object metadata decrypter"))
    }
}
