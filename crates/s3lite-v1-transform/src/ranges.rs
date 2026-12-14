//! Sizes and ranged reads of encrypted objects (nodes 3 section 3 and 3A section 5).

use s3lite_stored_model::{EncryptionRecord, ObjectVersion, ReadPlan, TransformError};
use std::ops::Range;

/// The client bytes and the stored bytes of one full package.
pub(crate) const PAYLOAD: u64 = 1 << 16;
pub(crate) const PACKAGE: u64 = PAYLOAD + 32;

const DAMAGED: TransformError = TransformError::Damaged("encrypted size");

pub(crate) fn encrypted_size(plain_size: u64) -> Result<u64, TransformError> {
    s3lite_sio::encrypted_size(plain_size).map_err(|_| TransformError::Invalid("plaintext size"))
}

pub(crate) fn decrypted_size(stored_size: u64) -> Result<u64, TransformError> {
    s3lite_sio::decrypted_size(stored_size).map_err(|_| DAMAGED)
}

pub(crate) fn is_multipart(record: &EncryptionRecord, version: &ObjectVersion) -> bool {
    let is_stream = |size: &i64| u64::try_from(*size).is_ok_and(|size| decrypted_size(size).is_ok());
    record.multipart
        && version.parts.stored_sizes.iter().all(is_stream)
        && etag(version).is_none_or(|etag| etag.len() != 32)
}

/// The `etag` entry of a version; objects written long ago name it `md5Sum`.
fn etag(version: &ObjectVersion) -> Option<&[u8]> {
    let user = version.user.as_deref().unwrap_or_default();
    let entry = |wanted: &[u8]| user.iter().find(|(name, _)| name == wanted);
    let found = entry(b"etag").or_else(|| entry(b"md5Sum"));
    found.map(|(_, value)| value.as_slice())
}

/// The read of an empty object.
pub(crate) fn nothing() -> ReadPlan {
    ReadPlan {
        first_part: 0,
        stored_offset: 0,
        stored_length: 0,
        sequence: 0,
        skip_stream: 0,
        skip_content: 0,
    }
}

/// Where a client byte lives.
struct Place {
    part: usize,
    /// The client bytes of the part before it.
    within: u64,
    /// The stored bytes of the parts before the part.
    before: u64,
}

/// `at` is below the sum of `plain`.
fn place(plain: &[u64], stored: &[u64], at: u64) -> Place {
    let mut found = Place {
        part: 0,
        within: at,
        before: 0,
    };
    while found.within >= plain[found.part] {
        found.within -= plain[found.part];
        found.before = found.before.saturating_add(stored[found.part]);
        found.part += 1;
    }
    found
}

pub(crate) fn plan(stored: &[u64], wanted: Range<u64>) -> Result<ReadPlan, TransformError> {
    let plain = stored
        .iter()
        .map(|size| decrypted_size(*size))
        .collect::<Result<Vec<_>, _>>()?;
    let total = plain
        .iter()
        .try_fold(0u64, |sum, size| sum.checked_add(*size))
        .ok_or(DAMAGED)?;
    if total == 0 && wanted == (0..0) {
        return Ok(nothing());
    }
    if wanted.start >= wanted.end || wanted.end > total {
        return Err(TransformError::OutOfRange);
    }
    let first = place(&plain, stored, wanted.start);
    let last = place(&plain, stored, wanted.end - 1);
    let package = first.within / PAYLOAD;
    let stored_offset = first.before.saturating_add(package * PACKAGE);
    let last_end = ((last.within / PAYLOAD + 1) * PACKAGE).min(stored[last.part]);
    Ok(ReadPlan {
        first_part: first.part,
        stored_offset,
        stored_length: last.before.saturating_add(last_end) - stored_offset,
        sequence: u32::try_from(package).expect("a part has at most 2^32 packages"),
        skip_stream: first.within % PAYLOAD,
        skip_content: 0,
    })
}
