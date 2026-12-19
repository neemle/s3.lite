//! The record of a drive as the container of the current format: a document of the first form (an `xl.json`) is loaded by
//! converting it, as the server does, and is held as the container of the version it converts to.
use std::borrow::Cow;

use s3lite_stored_model::MetadataError;
use s3lite_types::cmd::{StorageError, XlMetaV2, is_xl2_v1_format};

/// The container the record is, or the one the server converts it to when it is a document of the first form; refused as the
/// server refuses a record it cannot load.
pub fn container_of(record: &[u8]) -> anyhow::Result<Cow<'_, [u8]>> {
    if is_xl2_v1_format(record) {
        return Ok(Cow::Borrowed(record));
    }
    let mut loaded = XlMetaV2::default();
    loaded.load_or_convert(record)?;
    loaded.append_to(Vec::new()).map(Cow::Owned)
}

/// The error of the server for a record it cannot load.
pub fn load_failure(error: MetadataError) -> anyhow::Error {
    // A record whose checksum does not match is a corrupt file for the drive, as the server's loader says it.
    match error {
        MetadataError::Corrupt("checksum") => StorageError::FileCorrupt.into(),
        other => crate::stored::read::failed(other),
    }
}
