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

fn columns(parts: &Parts) -> Result<(), MetadataError> {
    let count = parts.numbers.len();
    let lengths = [
        Some(parts.stored_sizes.len()),
        parts.client_sizes.as_ref().map(Vec::len).or((count > 0).then_some(0)),
        parts.etags.as_ref().map(Vec::len),
        parts.indexes.as_ref().map(Vec::len),
    ];
    if lengths.iter().flatten().any(|length| *length != count) {
        return Err(MetadataError::Invalid("part columns"));
    }
    if parts.stored_sizes.iter().any(|size| *size < 0) {
        return Err(MetadataError::Invalid("part size"));
    }
    Ok(())
}

pub(crate) fn object(object: &ObjectVersion) -> Result<(), MetadataError> {
    let (data, parity) = (object.erasure.data_shards, object.erasure.parity_shards);
    if data == 0 || data < parity {
        return Err(MetadataError::Invalid("shard counts"));
    }
    modified(object.modified_ns)?;
    columns(&object.parts)
}
