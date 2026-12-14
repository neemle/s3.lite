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

pub(crate) fn shown(kind: SseKind, object_key: Option<&SecretKey>, stored: &str) -> Result<String, TransformError> {
    if stored.contains('-') {
        return Ok(stored.to_string());
    }
    let bytes = hex::decode(stored).map_err(|_| TransformError::Damaged("etag"))?;
    if bytes.len() <= PLAIN_BYTES {
        return Ok(stored.to_string());
    }
    if kind != SseKind::Managed {
        return Ok(stored[stored.len() - SHOWN_DIGITS..].to_string());
    }
    let object_key = object_key.ok_or(TransformError::Invalid("object key required"))?;
    keys::open_value(object_key, SealedField::ETag, &bytes).map(hex::encode)
}

pub(crate) fn multipart(part_etags: &[&str]) -> String {
    let mut digest = Md5::new();
    for etag in part_etags {
        digest.update(hex::decode(etag).unwrap_or_else(|_| etag.as_bytes().to_vec()));
    }
    format!("{}-{}", hex::encode(digest.finalize()), part_etags.len())
}
