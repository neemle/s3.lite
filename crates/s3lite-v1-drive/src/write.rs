//! Writing a version record outside an upload commit. The record of an existing object is never written in place.

use crate::drive::V1Drive;
use crate::errors::{from_io, from_metadata};
use crate::files::Mode;
use crate::records::{Object, alive, directories, dropped};
use s3lite_stored_model::{
    DataDirectory, DriveError, Journal, Location, NewVersion, ObjectFile, SystemPlace, Version, VersionEntry, VersionKind,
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
    if old.listed.kind == VersionKind::Legacy {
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
        cancel: &AtomicBool,
    ) -> Result<Vec<DataDirectory>, DriveError> {
        let (_, mut journal) = self.current(&self.record_of(object)?)?;
        let before = directories(&journal);
        self.apply(&mut journal, write.version, write.inline)?;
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
        cancel: &AtomicBool,
    ) -> Result<Vec<DataDirectory>, DriveError> {
        let object = self.object(at)?;
        let marker = matches!(write.version, Version::DeleteMarker(_));
        let unused = if write.first {
            self.write_first(&object, write, cancel).map(|()| Vec::new())?
        } else {
            self.write_next(&object, write, cancel)?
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
        let journal = self.journal(&self.record_of(&object)?)?;
        let mut journal = journal.ok_or(DriveError::FileNotFound)?;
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
