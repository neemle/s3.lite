//! Writing a version record outside an upload commit. The record of an existing object is never written in place.

use crate::drive::V1Drive;
use crate::errors::{from_io, from_metadata};
use crate::files::Mode;
use crate::records::{Form, Object, absent, alive, directories, dropped};
use s3lite_stored_model::{
    DataDirectory, DriveError, Journal, Location, MetadataError, NewVersion, ObjectFile, SystemPlace, Version,
    VersionEntry, VersionId,
};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

/// What is flushed around the rename of a record.
#[derive(Clone, Copy)]
pub(crate) struct Flush {
    pub contents: bool,
    /// The object directory, after the rename.
    pub directory: bool,
}

/// The inline shard a record write leaves alone: one that brings none replaces it only for an empty object.
fn kept_shard(version: &Version, held: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let Version::Object(object) = version else {
        return None;
    };
    let empty = object.size == 0;
    held.map(|held| if empty { Vec::new() } else { held })
}

/// A metadata update names what it changes.
fn names_metadata(version: &Version) -> bool {
    match version {
        Version::Object(object) => object.system.is_some() || object.user.is_some(),
        Version::DeleteMarker(marker) => marker.system.is_some(),
        Version::Legacy(_) | Version::Unreadable(_) => false,
    }
}

fn updatable(old: Option<&VersionEntry>) -> Result<&VersionEntry, DriveError> {
    let old = old.ok_or(DriveError::VersionNotFound)?;
    if matches!(old.version, Version::Legacy(_) | Version::DeleteMarker(_)) {
        return Err(DriveError::MethodNotAllowed);
    }
    Ok(old)
}

impl V1Drive {
    /// Renames a staged record into place.
    pub(crate) fn publish(&self, staged: &Path, record: &Path, cancel: &AtomicBool) -> Result<(), DriveError> {
        alive(cancel)?;
        self.files.rename(staged, record).map_err(|error| match error.kind() {
            ErrorKind::NotFound => DriveError::CommitRecordMissing,
            _ => from_io(&error),
        })
    }

    pub(crate) fn stage(&self, staged: &Path, mut bytes: &[u8], flush: bool) -> Result<(), DriveError> {
        self.put(staged, &mut bytes, Mode::Replace)?;
        if flush {
            self.flush(staged)?;
        }
        Ok(())
    }

    /// Replaces the record of an object by way of the staging directory.
    pub(crate) fn replace_record(
        &self,
        object: &Object<'_>,
        journal: &Journal,
        flush: Flush,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        let bytes = self.encode(journal)?;
        let record = self.record_of(object)?;
        let staging = self.formats.layout.system_path(SystemPlace::Staging(Uuid::new_v4().into_bytes()));
        let staged = self.file_of(&self.settings.root, &staging, ObjectFile::Record)?;
        let result = self.stage(&staged, &bytes, flush.contents).and_then(|()| {
            self.make_parent(&record)?;
            self.publish(&staged, &record, cancel)
        });
        let _ = self.files.remove_tree(&self.settings.root.join(&staging));
        result?;
        if flush.directory {
            self.flush(&object.directory())?;
        }
        Ok(())
    }

    /// The first record of a new object, written in place.
    fn write_first(&self, object: &Object<'_>, write: NewVersion, cancel: &AtomicBool) -> Result<(), DriveError> {
        let mut journal = Journal::default();
        self.apply(&mut journal, write.version, write.inline)?;
        let bytes = self.encode(&journal)?;
        let record = self.record_of(object)?;
        alive(cancel)?;
        self.stage(&record, &bytes, self.flushes_first_record(object.at))
    }

    /// The data directories no version refers to any more are answered, and left on the drive.
    fn write_next(
        &self,
        object: &Object<'_>,
        write: NewVersion,
        free: Option<VersionId>,
        cancel: &AtomicBool,
    ) -> Result<Vec<DataDirectory>, DriveError> {
        let (_, mut journal) = self.current(&self.record_of(object)?)?;
        let before = directories(&journal);
        let id = write.version.id();
        let held = self.formats.metadata.inline_shard(&journal, id).map(<[u8]>::to_vec);
        let inline = write.inline.or_else(|| kept_shard(&write.version, held));
        self.keep_remote(&mut journal, id, free)?;
        self.apply(&mut journal, write.version, inline)?;
        let flush = Flush {
            contents: true,
            directory: true,
        };
        self.replace_record(object, &journal, flush, cancel)?;
        Ok(dropped(before, &journal))
    }

    pub(crate) fn add_version(
        &self,
        at: Location<'_>,
        write: NewVersion,
        free: Option<VersionId>,
        cancel: &AtomicBool,
    ) -> Result<Vec<DataDirectory>, DriveError> {
        let object = self.object(at)?;
        let marker = matches!(write.version, Version::DeleteMarker(_));
        let unused = if write.first {
            self.write_first(&object, write, cancel).map(|()| Vec::new())?
        } else {
            self.write_next(&object, write, free, cancel)?
        };
        self.count_writes(at.volume, u64::from(marker));
        Ok(unused)
    }

    pub(crate) fn change_version(
        &self,
        at: Location<'_>,
        version: Version,
        persist: bool,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        if !names_metadata(&version) {
            return Err(DriveError::InvalidArgument);
        }
        let object = self.object(at)?;
        let id = version.id();
        let (bytes, form) = self.raw(&object.volume, at.path)?.ok_or_else(|| absent(id))?;
        if form != Form::Current {
            return Err(DriveError::VersionNotFound);
        }
        let mut journal = match self.formats.metadata.decode(&bytes) {
            Ok(journal) => journal,
            Err(MetadataError::Unrecognized) => return Err(DriveError::VersionNotFound),
            Err(error) => return Err(from_metadata(error)),
        };
        let version = self.merged(&updatable(journal.find(version.id()))?.version, version)?;
        let format = &self.formats.metadata;
        let entry = format.seal(version, self.settings.writer_stamp).map_err(from_metadata)?;
        format.add(&mut journal, entry).map_err(from_metadata)?;
        let flush = Flush {
            contents: persist,
            directory: false,
        };
        self.replace_record(&object, &journal, flush, cancel)
    }
}
