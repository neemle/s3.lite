//! The writes of a drive that add a version to a record or update the metadata of one: what the server does for a
//! `FileInfo`, done on the journal of the codec.
pub(crate) mod entries;
mod marker;
mod object;
mod update;

use anyhow::anyhow;
use s3lite_stored_model::{Journal, MetadataError, Version};
use s3lite_types::cmd::{FileInfo, StorageError};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

use crate::format::V1MetadataFormat;
use crate::rules::{inline, order, validity};
use crate::wire::container;
pub(crate) use update::update;

/// The words of the server for what the codec refuses to write or to load.
pub(crate) fn failure(error: MetadataError) -> anyhow::Error {
    match error {
        MetadataError::TooManyVersions => StorageError::MaxVersionsExceeded.into(),
        MetadataError::Invalid(_) => anyhow!("internal error: invalid version entry generated"),
        // the loader of the server names a record that does not match its checksum or cannot hold its versions so
        MetadataError::Corrupt("checksum" | "version count") => StorageError::FileCorrupt.into(),
        other => other.into(),
    }
}

/// The 16 bytes of a version id; an empty id is the null version, as is the id `null`.
pub(crate) fn identifier(text: &str) -> anyhow::Result<[u8; 16]> {
    let text = if text.is_empty() { NULL_VERSION_ID } else { text };
    if text == NULL_VERSION_ID {
        return Ok([0; 16]);
    }
    Ok(*uuid::Uuid::parse_str(text)?.as_bytes())
}

fn data_directory(text: &str) -> anyhow::Result<[u8; 16]> {
    if text.is_empty() {
        return Ok([0; 16]);
    }
    Ok(*uuid::Uuid::parse_str(text)?.as_bytes())
}

/// Whether the write brings the data of the version into the record: it has some, or it has none to hold.
pub(crate) fn carries_data(info: &FileInfo) -> bool {
    info.size == 0 || info.data.as_ref().is_some_and(|data| !data.is_empty())
}

pub(crate) fn add(format: &V1MetadataFormat, journal: &mut Journal, info: &FileInfo) -> anyhow::Result<()> {
    // metadata no shard size can be derived from is kept off the drive here, whatever the readers would make of it
    if info.has_negative_part_size() {
        return Err(StorageError::FileCorrupt.into());
    }
    let id = identifier(&info.version_id)?;
    let data_dir = data_directory(&info.data_dir)?;
    let version = if info.deleted {
        Version::DeleteMarker(marker::of(info, id))
    } else {
        Version::Object(Box::new(object::of(info, id, data_dir)))
    };
    if let Version::Object(object) = &version {
        validity::modified(object.modified_ns).map_err(failure)?;
    }
    let entry = format.sealer().rewrite(version, format.writer_stamp).map_err(failure)?;
    order::put(journal, entry, format.max_versions).map_err(failure)?;
    if !info.deleted && carries_data(info) {
        // the key is the id as the caller wrote it, which is not always the one the readers look for
        let key = if info.version_id.is_empty() { NULL_VERSION_ID } else { info.version_id.as_str() };
        inline::set_keyed(journal, key.as_bytes().to_vec(), info.data.clone().unwrap_or_default());
        // the server writes the section again from its entries
        journal.inline_tail.clear();
    }
    Ok(())
}

pub(crate) fn with_version(format: &V1MetadataFormat, record: &[u8], info: &FileInfo) -> anyhow::Result<Vec<u8>> {
    // a record that cannot be loaded is no record to start from: the drive decides what to do about it
    let mut journal = if record.is_empty() {
        Journal::default()
    } else {
        container::decode(&format.sealer(), record).map_err(failure)?
    };
    add(format, &mut journal, info)?;
    Ok(container::encode(&format.naming, &journal))
}

pub(crate) fn with_updated_metadata(
    format: &V1MetadataFormat,
    record: &[u8],
    info: &FileInfo,
) -> anyhow::Result<Vec<u8>> {
    let mut journal = container::decode(&format.sealer(), record).map_err(failure)?;
    update(format, &mut journal, info)?;
    Ok(container::encode(&format.naming, &journal))
}
