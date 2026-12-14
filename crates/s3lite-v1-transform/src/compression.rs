//! The compression entries, the stored index and ranged reads of compressed objects (node 3C).

use crate::entries::Internal;
use crate::ranges::{self, PACKAGE, PAYLOAD};
use s3lite_s2::{Index, remove_index_headers, restore_index_headers};
use s3lite_stored_model::{CompressedPart, Compression, ObjectVersion, ReadPlan, TransformError};

pub(crate) const SCHEME: &str = "compression";
pub(crate) const ACTUAL_SIZE: &str = "actual-size";
pub(crate) const S2_SCHEME: &str = "klauspost/compress/s2";
const SNAPPY_SCHEME: &str = "golang/snappy/LZ77";

/// Above this many client bytes a part record keeps an index.
const INDEXED_ABOVE: u64 = 8 << 20;

const DAMAGED_PART: TransformError = TransformError::Damaged("part size");

pub(crate) fn scheme(stored: &Internal<'_>) -> Result<Option<Compression>, TransformError> {
    match stored.get(SCHEME) {
        None => Ok(None),
        Some(name) if name == S2_SCHEME.as_bytes() => Ok(Some(Compression::S2)),
        Some(name) if name == SNAPPY_SCHEME.as_bytes() => Ok(Some(Compression::Snappy)),
        Some(_) => Err(TransformError::Unsupported("compression scheme")),
    }
}

fn total(mut sizes: impl Iterator<Item = Result<u64, TransformError>>) -> Result<u64, TransformError> {
    sizes.try_fold(0u64, |sum, size| sum.checked_add(size?).ok_or(DAMAGED_PART))
}

fn unsigned(size: i64) -> Result<u64, TransformError> {
    u64::try_from(size).map_err(|_| DAMAGED_PART)
}

/// The client size of a version. A compressed or encrypted one records it, else it follows from the parts; any
/// other is as large as it is stored.
pub(crate) fn actual_size(
    stored: &Internal<'_>,
    version: &ObjectVersion,
    encrypted: impl FnOnce() -> Result<bool, TransformError>,
) -> Result<i64, TransformError> {
    let compressed = stored.get(SCHEME).is_some();
    if !compressed && !encrypted()? {
        return Ok(version.size);
    }
    if let Some(text) = stored.get(ACTUAL_SIZE).filter(|text| !text.is_empty()) {
        let size = std::str::from_utf8(text).ok().and_then(|text| text.parse().ok());
        return size.ok_or(TransformError::Damaged("actual size"));
    }
    if compressed {
        client_total(version)
    } else {
        decrypted_total(version)
    }
}

/// The client sizes of the parts added up; nothing for a version that stores something is damaged.
fn client_total(version: &ObjectVersion) -> Result<i64, TransformError> {
    let mut sizes = version.parts.client_sizes.iter().flatten();
    let sum = sizes.try_fold(0i64, |sum, size| sum.checked_add(*size).ok_or(DAMAGED_PART))?;
    if sum == 0 && version.size > 0 {
        return Err(DAMAGED_PART);
    }
    Ok(sum)
}

fn decrypted_total(version: &ObjectVersion) -> Result<i64, TransformError> {
    let parts = &version.parts.stored_sizes;
    let size = if parts.is_empty() {
        let stored = u64::try_from(version.size).map_err(|_| TransformError::Damaged("size"))?;
        ranges::decrypted_size(stored)?
    } else {
        total(
            parts
                .iter()
                .map(|size| unsigned(*size).and_then(ranges::decrypted_size)),
        )?
    };
    i64::try_from(size).map_err(|_| DAMAGED_PART)
}

pub(crate) fn stored_index(actual_size: u64, index_chunk: &[u8]) -> Option<Vec<u8>> {
    if actual_size <= INDEXED_ABOVE {
        return None;
    }
    let kept = remove_index_headers(index_chunk);
    (!kept.is_empty()).then_some(kept)
}

/// The compressed and client offsets of the last index entry at or before `wanted`.
fn lookup(index: &[u8], wanted: u64) -> Option<(u64, u64)> {
    let mut loaded = Index::default();
    loaded.load(&restore_index_headers(index)).ok()?;
    let (compressed, client) = loaded.find(i64::try_from(wanted).unwrap_or(i64::MAX)).ok()?;
    Some((compressed.unsigned_abs(), client.unsigned_abs()))
}

/// Where the read starts inside its first part.
struct Start {
    stored: u64,
    sequence: u32,
    skip_stream: u64,
    skip_content: u64,
}

/// The start an index gives; `None` where the part has no usable one.
fn indexed(part: &CompressedPart<'_>, encrypted: bool, skip: u64) -> Option<Start> {
    let (compressed, client) = lookup(part.index?, skip)?;
    let (package, skip_stream) = if encrypted {
        (compressed / PAYLOAD, compressed % PAYLOAD)
    } else {
        (0, 0)
    };
    let stored = if encrypted { package * PACKAGE } else { compressed };
    (stored < part.stored_size).then(|| Start {
        stored,
        sequence: u32::try_from(package).unwrap_or(u32::MAX),
        skip_stream,
        skip_content: skip.saturating_sub(client),
    })
}

pub(crate) fn plan(parts: &[CompressedPart<'_>], encrypted: bool, offset: u64) -> Result<ReadPlan, TransformError> {
    let stored_total = total(parts.iter().map(|part| Ok(part.stored_size)))?;
    let actual_total = total(parts.iter().map(|part| Ok(part.actual_size)))?;
    if actual_total == 0 && offset == 0 {
        return Ok(ranges::nothing());
    }
    if offset >= actual_total {
        return Err(TransformError::OutOfRange);
    }
    let (mut first_part, mut skip, mut before) = (0, offset, 0);
    while skip >= parts[first_part].actual_size {
        skip -= parts[first_part].actual_size;
        before += parts[first_part].stored_size;
        first_part += 1;
    }
    let found = (skip > 0).then(|| indexed(&parts[first_part], encrypted, skip));
    let start = found.flatten().unwrap_or(Start {
        stored: 0,
        sequence: 0,
        skip_stream: 0,
        skip_content: skip,
    });
    let stored_offset = before + start.stored;
    Ok(ReadPlan {
        first_part,
        stored_offset,
        stored_length: stored_total - stored_offset,
        sequence: start.sequence,
        skip_stream: start.skip_stream,
        skip_content: start.skip_content,
    })
}
