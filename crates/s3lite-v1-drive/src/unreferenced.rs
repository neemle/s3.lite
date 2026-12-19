//! Removing what a record does not refer to, as healing does.

use crate::drive::V1Drive;
use crate::errors::{from_io, from_metadata};
use crate::records::{Form, Object, directories};
use crate::write::Flush;
use s3lite_stored_model::{
    DataDirectory, DriveError, Journal, Location, MetadataError, StoredEntry, Version, VersionId, VersionKind,
};
use std::sync::atomic::AtomicBool;

/// The names a cleanup keeps cannot be listed while a body cannot be decoded.
fn listable(journal: &Journal) -> Result<(), DriveError> {
    for entry in &journal.versions {
        if let Version::Unreadable(unreadable) = &entry.version {
            return Err(from_metadata(unreadable.reason.clone()));
        }
    }
    Ok(())
}

fn objects(journal: &Journal) -> impl Iterator<Item = VersionId> {
    let objects = journal.versions.iter().filter(|entry| entry.listed.kind == VersionKind::Object);
    objects.map(|entry| entry.listed.id)
}

impl V1Drive {
    /// A name read as a UUID that is neither exactly a referred data directory nor the identity of an object version.
    fn is_unused(&self, name: &str, referred: &[DataDirectory], journal: &Journal) -> bool {
        match self.formats.layout.entry(name) {
            StoredEntry::DataDirectory(data) => {
                let version = objects(journal).any(|id| id.0 == data.0);
                !version && !referred.contains(&DataDirectory::Id(data))
            }
            StoredEntry::OtherUuidSpelling => true,
            _ => false,
        }
    }

    fn remove_unused_directories(&self, object: &Object<'_>, journal: &Journal) -> Result<(), DriveError> {
        let referred = directories(journal);
        let directory = object.directory();
        for entry in self.files.entries(&directory).map_err(|error| from_io(&error))? {
            if entry.directory && self.is_unused(&entry.name, &referred, journal) {
                self.discard(&directory.join(entry.name), true)?;
            }
        }
        Ok(())
    }

    pub(crate) fn clean(&self, at: Location<'_>, cancel: &AtomicBool) -> Result<(), DriveError> {
        let object = self.object(at)?;
        let (bytes, form) = self.raw(&object.volume, at.path)?.ok_or(DriveError::FileNotFound)?;
        if form != Form::Current {
            return Ok(());
        }
        let mut journal = match self.formats.metadata.decode(&bytes) {
            Ok(journal) => journal,
            Err(MetadataError::Unrecognized) => return Ok(()),
            Err(error) => return Err(from_metadata(error)),
        };
        listable(&journal)?;
        self.remove_unused_directories(&object, &journal)?;
        let read: Vec<VersionId> = objects(&journal).collect();
        if !self.retain_inline(&mut journal, &read, true) {
            return Ok(());
        }
        let flush = Flush {
            contents: true,
            directory: true,
        };
        self.replace_record(&object, &journal, flush, cancel)
    }
}
