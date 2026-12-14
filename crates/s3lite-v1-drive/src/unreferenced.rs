//! Removing what a record does not refer to, as healing does.

use crate::drive::V1Drive;
use crate::errors::from_io;
use crate::records::{Object, directories};
use crate::write::Flush;
use s3lite_stored_model::{DataDirectory, DriveError, Journal, Location, StoredEntry, Version};
use std::sync::atomic::AtomicBool;

fn unreadable(journal: &Journal) -> bool {
    journal.versions.iter().any(|entry| matches!(entry.version, Version::Unreadable(_)))
}

impl V1Drive {
    /// A name read as a UUID that is neither exactly a referred data directory nor the identity of a version.
    fn is_unused(&self, name: &str, referred: &[DataDirectory], journal: &Journal) -> bool {
        match self.formats.layout.entry(name) {
            StoredEntry::DataDirectory(data) => {
                let version = journal.versions.iter().any(|entry| entry.listed.id.0 == data.0);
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
                self.discard(&directory.join(entry.name), false)?;
            }
        }
        Ok(())
    }

    /// Drops the inline entries no version reads; `true` when there were any.
    fn drop_unused_inline(&self, journal: &mut Journal) -> bool {
        let read: Vec<*const u8> = journal
            .versions
            .iter()
            .filter_map(|entry| self.formats.metadata.inline_shard(journal, entry.listed.id))
            .map(<[u8]>::as_ptr)
            .collect();
        let held = journal.inline.len();
        journal.inline.retain(|item| read.contains(&item.shard.as_ptr()));
        journal.inline.len() < held
    }

    pub(crate) fn clean(&self, at: Location<'_>, cancel: &AtomicBool) -> Result<(), DriveError> {
        let object = self.object(at)?;
        let journal = self.journal(&self.record_of(&object)?)?;
        let mut journal = journal.ok_or(DriveError::FileNotFound)?;
        if unreadable(&journal) {
            return Ok(());
        }
        self.remove_unused_directories(&object, &journal)?;
        if !self.drop_unused_inline(&mut journal) {
            return Ok(());
        }
        let flush = Flush {
            contents: true,
            directory: true,
        };
        self.replace_record(&object, &journal, flush, cancel)
    }
}
