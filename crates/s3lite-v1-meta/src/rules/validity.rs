use s3lite_stored_model::{ChecksumAlgorithm, CodingAlgorithm, MetadataError, ObjectVersion, Parts};

pub(crate) fn modified(modified_ns: i64) -> Result<(), MetadataError> {
    if modified_ns > 0 {
        Ok(())
    } else {
        Err(MetadataError::Invalid("modification time"))
    }
}

pub(crate) fn normalise_etags(parts: &mut Parts) {
    parts.etags = parts
        .etags
        .take()
        .filter(|etags| etags.iter().any(|etag| !etag.is_empty()));
}

/// The columns a version is sealed with hold one entry for each part. A record that has others is kept as it is, as the
/// server writes such columns again unchanged; only what a caller seals is held to this.
pub(crate) fn columns(parts: &Parts) -> Result<(), MetadataError> {
    let count = parts.numbers.len();
    let lengths = [parts.etags.as_ref().map(Vec::len), parts.indexes.as_ref().map(Vec::len)];
    if lengths.iter().flatten().any(|length| *length != count) {
        return Err(MetadataError::Invalid("part columns"));
    }
    Ok(())
}

pub(crate) fn object(object: &ObjectVersion) -> Result<(), MetadataError> {
    if object.erasure.coding != CodingAlgorithm::ReedSolomon {
        return Err(MetadataError::Invalid("coding algorithm"));
    }
    if object.erasure.checksum != ChecksumAlgorithm::HighwayStreaming {
        return Err(MetadataError::Invalid("checksum algorithm"));
    }
    let (data, parity) = (object.erasure.data_shards, object.erasure.parity_shards);
    if data == 0 || data < parity {
        return Err(MetadataError::Invalid("shard counts"));
    }
    if object.parts.stored_sizes.iter().any(|size| *size < 0) {
        return Err(MetadataError::Invalid("part size"));
    }
    Ok(())
}

/// Whether the server takes the object for a valid version, as it does when it names the data directory of it: its algorithms
/// are set, its shards counted, and it has a time. A version that is not has no data directory to name.
pub(crate) fn complete(object: &ObjectVersion) -> bool {
    let (data, parity) = (object.erasure.data_shards, object.erasure.parity_shards);
    let named = object.erasure.coding == CodingAlgorithm::ReedSolomon
        && object.erasure.checksum == ChecksumAlgorithm::HighwayStreaming;
    named && data > 0 && data >= parity && object.modified_ns > 0
}

/// Whether the reason is one of the guards an object is held to when it is written, which the loader of the server does
/// not know: a record that has such an object is still a record.
pub(crate) fn is_guard(reason: &MetadataError) -> bool {
    matches!(
        reason,
        MetadataError::Invalid("part size" | "shard counts" | "coding algorithm" | "checksum algorithm")
    )
}
