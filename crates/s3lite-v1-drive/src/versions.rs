//! Reading a record and one version of it.

use crate::drive::V1Drive;
use crate::errors::{found, from_metadata, from_shards};
use crate::records::{Form, Object};
use s3lite_stored_model::{
    DriveError, Journal, Location, ObjectFile, ObjectVersion, PartHome, ReadVersion, ShardGeometry, Version,
    VersionEntry, VersionId,
};
use std::path::PathBuf;

/// One inline block: the largest data that comes with a record.
const INLINE_BLOCK: u64 = 128 * 1024;

/// The geometry a version was coded with; a count no shard set can have is a damaged record.
pub(crate) fn geometry(version: &ObjectVersion) -> Result<ShardGeometry, DriveError> {
    let count = |shards: usize| u8::try_from(shards).map_err(|_| DriveError::FileCorrupt);
    Ok(ShardGeometry {
        data_shards: count(version.erasure.data_shards)?,
        parity_shards: count(version.erasure.parity_shards)?,
        block_size: version.erasure.block_size,
    })
}

/// The version asked for, or the first that is not a free version.
fn select(journal: &Journal, id: Option<VersionId>) -> Result<&VersionEntry, DriveError> {
    match id {
        Some(id) => journal.find(id).ok_or(DriveError::VersionNotFound),
        None => {
            let visible = journal.versions.iter().find(|entry| !entry.flags.free_version);
            visible.ok_or(DriveError::FileNotFound)
        }
    }
}

/// The version with its place among the versions that are not free versions.
fn placed(journal: &Journal, entry: &VersionEntry) -> Result<ReadVersion, DriveError> {
    if let Version::Unreadable(unreadable) = &entry.version {
        return Err(from_metadata(unreadable.reason.clone()));
    }
    let visible: Vec<&VersionEntry> = journal.versions.iter().filter(|entry| !entry.flags.free_version).collect();
    let place = visible.iter().position(|other| other.listed.id == entry.listed.id);
    let newer = place.and_then(|place| place.checked_sub(1));
    Ok(ReadVersion {
        version: entry.version.clone(),
        data: None,
        latest: place == Some(0),
        versions: visible.len(),
        successor_modified_ns: newer.map(|newer| visible[newer].listed.modified_ns),
    })
}

impl V1Drive {
    pub(crate) fn internal<'key>(&self, key: &'key [u8]) -> Option<&'key str> {
        let key = std::str::from_utf8(key).ok()?;
        self.formats.layout.internal_name(key)
    }

    pub(crate) fn has_system(&self, system: &[(Vec<u8>, Vec<u8>)], name: &str, wanted: &[u8]) -> bool {
        system.iter().any(|(key, value)| self.internal(key) == Some(name) && value == wanted)
    }

    pub(crate) fn moved_away(&self, version: &ObjectVersion) -> bool {
        self.has_system(version.system.as_deref().unwrap_or_default(), "transition-status", b"complete")
    }

    fn first_part(&self, object: &Object<'_>, version: &ObjectVersion, number: i64) -> Result<PathBuf, DriveError> {
        let number = u32::try_from(number).map_err(|_| DriveError::FileCorrupt)?;
        let home = PartHome::DataDirectory(version.data_dir);
        self.file_of(&object.volume, object.at.path, ObjectFile::Part(home, number))
    }

    fn has_first_part(&self, object: &Object<'_>, version: &ObjectVersion) -> Result<bool, DriveError> {
        let Some(number) = version.parts.numbers.first() else {
            return Ok(false);
        };
        let part = self.first_part(object, version, *number)?;
        Ok(found(self.files.info(&part))?.is_some_and(|info| !info.directory))
    }

    /// The single part of a small version that has no transition status at all; `None` for any other.
    fn small_part(&self, object: &Object<'_>, version: &ObjectVersion) -> Result<Option<Vec<u8>>, DriveError> {
        let [number] = version.parts.numbers[..] else {
            return Ok(None);
        };
        let client = version.parts.client_sizes.as_ref().and_then(|sizes| sizes.first().copied());
        let size = u64::try_from(client.unwrap_or(version.size)).unwrap_or(u64::MAX);
        let coder = self.formats.shards.coder(geometry(version)?).map_err(from_shards)?;
        let length = coder.data_length(Some(size)).map_err(from_shards)?;
        let mut system = version.system.iter().flatten();
        let transition = system.any(|(key, _)| self.internal(key) == Some("transition-status"));
        if length.is_none_or(|length| length > INLINE_BLOCK) || transition {
            return Ok(None);
        }
        // a small version whose part is gone has no data to return: that is the missing file, not an empty answer
        let part = found(self.files.read(&self.first_part(object, version, number)?))?;
        part.map(Some).ok_or(DriveError::FileNotFound)
    }

    /// The inline entry is the data of a version marked as held with the record, while its data is here, and of an
    /// empty object or the null version also without the mark. Of another version a part file wins over it.
    fn data_of(
        &self,
        object: &Object<'_>,
        journal: &Journal,
        entry: &VersionEntry,
    ) -> Result<Option<Vec<u8>>, DriveError> {
        let Version::Object(version) = &entry.version else {
            return Ok(None);
        };
        let inline = self.formats.metadata.inline_shard(journal, entry.listed.id).map(<[u8]>::to_vec);
        let taken = if entry.flags.inline_data {
            entry.flags.data_on_drive
        } else {
            version.size == 0 || entry.listed.id.0 == [0; 16] || !self.has_first_part(object, version)?
        };
        if taken && inline.is_some() {
            return Ok(inline);
        }
        self.small_part(object, version)
    }

    pub(crate) fn version(
        &self,
        at: Location<'_>,
        id: Option<VersionId>,
        with_data: bool,
    ) -> Result<ReadVersion, DriveError> {
        let object = self.object(at)?;
        let held = self.held(&object)?;
        let journal = held.map(|held| held.journal).ok_or(match id {
            Some(_) => DriveError::VersionNotFound,
            None => DriveError::FileNotFound,
        })?;
        let entry = select(&journal, id)?;
        let mut read = placed(&journal, entry)?;
        if with_data {
            read.data = self.data_of(&object, &journal, entry)?;
        }
        Ok(read)
    }

    /// The record, without its inline data unless asked; one that cannot be read is given as it is.
    pub(crate) fn without_data(&self, bytes: Vec<u8>) -> Result<Vec<u8>, DriveError> {
        let Ok(mut journal) = self.formats.metadata.decode(&bytes) else {
            return Ok(bytes);
        };
        if journal.inline.is_empty() && journal.inline_tail.is_empty() {
            return Ok(bytes);
        }
        journal.inline.clear();
        journal.inline_tail.clear();
        self.encode(&journal)
    }

    pub(crate) fn record(&self, at: Location<'_>, with_data: bool) -> Result<Vec<u8>, DriveError> {
        let object = self.object(at)?;
        let (bytes, form) = self.raw(&object.volume, at.path)?.ok_or(DriveError::FileNotFound)?;
        if form != Form::Current {
            return self.encode(&self.convert(&bytes, false)?);
        }
        if with_data {
            return Ok(bytes);
        }
        self.without_data(bytes)
    }
}
