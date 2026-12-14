//! The ETag forms of encrypted objects (node 3A section 4).

use crate::keys;
use md5::{Digest, Md5};
use s3lite_stored_model::{SealedField, SecretKey, SseKind, TransformError};

/// The longest value that cannot be a sealed one: an MD5 digest.
const PLAIN_BYTES: usize = 16;
const SHOWN_DIGITS: usize = 32;

pub(crate) fn stored(object_key: &SecretKey, source: &[u8]) -> String {
    hex::encode(keys::seal_value(object_key, SealedField::ETag, source))
}

/// A value that cannot be decoded or opened is shown as stored.
pub(crate) fn shown(kind: SseKind, object_key: Option<&SecretKey>, stored: &str) -> Result<String, TransformError> {
    let as_stored = || Ok(stored.to_string());
    if stored.contains('-') {
        return as_stored();
    }
    let Ok(bytes) = hex::decode(stored) else {
        return as_stored();
    };
    if bytes.len() <= PLAIN_BYTES {
        return as_stored();
    }
    if kind != SseKind::Managed {
        return Ok(stored[stored.len() - SHOWN_DIGITS..].to_string());
    }
    let object_key = object_key.ok_or(TransformError::Invalid("object key required"))?;
    keys::open_value(object_key, SealedField::ETag, &bytes)
        .map_or_else(|_| as_stored(), |source| Ok(hex::encode(source)))
}

pub(crate) fn multipart(part_etags: &[&str]) -> String {
    let mut digest = Md5::new();
    for etag in part_etags {
        let etag = etag.trim_matches('"');
        digest.update(hex::decode(etag).unwrap_or_else(|_| etag.as_bytes().to_vec()));
    }
    format!("{}-{}", hex::encode(digest.finalize()), part_etags.len())
}
