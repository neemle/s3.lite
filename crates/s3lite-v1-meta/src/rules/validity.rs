use s3lite_stored_model::{MetadataError, ObjectVersion, Parts};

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
    let (data, parity) = (object.erasure.data_shards, object.erasure.parity_shards);
    if data == 0 || data < parity {
        return Err(MetadataError::Invalid("shard counts"));
    }
    modified(object.modified_ns)?;
    if object.parts.stored_sizes.iter().any(|size| *size < 0) {
        return Err(MetadataError::Invalid("part size"));
    }
    Ok(())
}
