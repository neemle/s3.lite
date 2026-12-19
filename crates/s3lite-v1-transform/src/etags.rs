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

/// The sealed bytes of a stored value, or None for a value that cannot be one: a multipart tag, a text that is no hex,
/// or one no longer than an MD5 digest.
fn sealed_bytes(stored: &str) -> Option<Vec<u8>> {
    if stored.contains('-') {
        return None;
    }
    hex::decode(stored).ok().filter(|bytes| bytes.len() > PLAIN_BYTES)
}

/// The value of a managed-key object as its client sees it: a value that is no more than a digest long was never sealed
/// and is shown in lower case as hex text; a longer one is opened with the object key; what is no hex text, or cannot be
/// opened, is shown as written. It cannot fail: the key it needs is the one given.
pub(crate) fn managed(object_key: &SecretKey, stored: &str) -> String {
    match hex::decode(stored) {
        Ok(bytes) if bytes.len() > PLAIN_BYTES => opened(object_key, stored, &bytes),
        Ok(bytes) => hex::encode(bytes),
        Err(_) => stored.to_string(),
    }
}

fn opened(object_key: &SecretKey, stored: &str, bytes: &[u8]) -> String {
    keys::open_value(object_key, SealedField::ETag, bytes).map_or_else(|_| stored.to_string(), hex::encode)
}

/// A value that cannot be decoded or opened is shown as stored.
pub(crate) fn shown(kind: SseKind, object_key: Option<&SecretKey>, stored: &str) -> Result<String, TransformError> {
    let Some(bytes) = sealed_bytes(stored) else {
        return Ok(stored.to_string());
    };
    if kind != SseKind::Managed {
        return Ok(stored[stored.len() - SHOWN_DIGITS..].to_string());
    }
    let object_key = object_key.ok_or(TransformError::Invalid("object key required"))?;
    Ok(opened(object_key, stored, &bytes))
}

pub(crate) fn multipart(part_etags: &[&str]) -> String {
    let mut digest = Md5::new();
    for etag in part_etags {
        let etag = etag.trim_matches('"');
        digest.update(hex::decode(etag).unwrap_or_else(|_| etag.as_bytes().to_vec()));
    }
    format!("{}-{}", hex::encode(digest.finalize()), part_etags.len())
}
