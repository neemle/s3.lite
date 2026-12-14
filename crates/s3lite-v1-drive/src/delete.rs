//! Removing versions: the record changes first, the data goes after.

use crate::drive::V1Drive;
use crate::errors::{from_io, from_metadata};
use crate::records::{Object, alive, directories, dropped};
use crate::write::Flush;
use s3lite_stored_model::{
    DataDirId, DataDirectory, Deletion, DriveError, Journal, Location, NewVersion, ObjectDeletions, ObjectFile,
    Version, VersionId,
};
use std::sync::atomic::AtomicBool;

/// The changed journal of an object and how it is to be stored.
struct Change {
    journal: Journal,
    /// The data directories its versions referred to before.
    before: Vec<DataDirectory>,
    restore: Option<DataDirId>,
    /// Data a version still names, that is to go all the same.
    expired: Vec<DataDirectory>,
    flush: Flush,
}

/// What one request has done to the versions of an object.
#[derive(Default)]
struct Done {
    removed: u64,
    marked: u64,
    restores: u64,
    expired: Vec<DataDirectory>,
}

impl V1Drive {
    /// Removes a version; `false` when the journal has none of that identity.
    fn take(&self, journal: &mut Journal, id: VersionId) -> Result<bool, DriveError> {
        let Some(old) = journal.find(id).map(|entry| entry.version.clone()) else {
            return Ok(false);
        };
        self.formats.metadata.remove(journal, id).map_err(from_metadata)?;
        self.remember(journal, &old)?;
        Ok(true)
    }

    /// Brings back the record kept in a replaced data directory.
    fn restore(&self, object: &Object<'_>, data: DataDirId, cancel: &AtomicBool) -> Result<(), DriveError> {
        let backup = self.file_of(&object.volume, object.at.path, ObjectFile::RecordBackup(data))?;
        let record = self.record_of(object)?;
        alive(cancel)?;
        self.files.rename(&backup, &record).map_err(|error| from_io(&error))
    }

    /// Stores what is left of a record, then moves the data no version needs.
    fn settle(&self, object: &Object<'_>, change: Change, cancel: &AtomicBool) -> Result<(), DriveError> {
        let emptied = change.journal.versions.is_empty();
        match (emptied, change.restore) {
            (false, _) => self.replace_record(object, &change.journal, change.flush, cancel)?,
            (true, Some(data)) => self.restore(object, data, cancel)?,
            (true, None) => {
                let record = self.record_of(object)?;
                alive(cancel)?;
                self.discard(&record, false)?;
            }
        }
        self.discard_data(object, &dropped(change.before, &change.journal));
        self.discard_data(object, &change.expired);
        if emptied {
            self.prune(&object.directory(), &object.volume);
        }
        Ok(())
    }

    fn remove_one(
        &self,
        at: Location<'_>,
        id: VersionId,
        restore: Option<DataDirId>,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        let object = self.object(at)?;
        let journal = self.journal(&self.record_of(&object)?)?;
        let mut journal = journal.ok_or(DriveError::FileNotFound)?;
        let before = directories(&journal);
        if !self.take(&mut journal, id)? {
            return Err(DriveError::VersionNotFound);
        }
        let restored = journal.versions.is_empty() && restore.is_some();
        let flush = Flush {
            contents: true,
            directory: false,
        };
        let change = Change {
            journal,
            before,
            restore,
            expired: Vec::new(),
            flush,
        };
        self.settle(&object, change, cancel)?;
        if restored {
            self.take_back_write(at.volume);
        } else {
            self.count_deletes(1);
        }
        Ok(())
    }

    fn expire_one(&self, at: Location<'_>, id: VersionId, cancel: &AtomicBool) -> Result<(), DriveError> {
        let object = self.object(at)?;
        let journal = self.journal(&self.record_of(&object)?)?;
        let mut journal = journal.ok_or(DriveError::FileNotFound)?;
        let before = directories(&journal);
        let expired = self.expire(&mut journal, id)?.ok_or(DriveError::VersionNotFound)?;
        let flush = Flush {
            contents: true,
            directory: false,
        };
        let change = Change {
            journal,
            before,
            restore: None,
            expired,
            flush,
        };
        self.settle(&object, change, cancel)
    }

    pub(crate) fn remove_version(
        &self,
        at: Location<'_>,
        deletion: Deletion,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        match deletion {
            Deletion::Remove { id, restore } => self.remove_one(at, id, restore, cancel),
            Deletion::Mark { marker, create } => {
                let object = self.object(at)?;
                if !create && self.load(&self.record_of(&object)?)?.is_none() {
                    return Err(DriveError::FileNotFound);
                }
                let write = NewVersion {
                    version: Version::DeleteMarker(marker),
                    inline: None,
                    first: false,
                };
                let unused = self.add_version(at, write, cancel)?;
                self.discard_data(&object, &unused);
                Ok(())
            }
            Deletion::ExpireRestored { id } => self.expire_one(at, id, cancel),
        }
    }

    /// Applies one deletion to a journal; a missing version is ignored unless a marker is added.
    fn delete_from(
        &self,
        journal: &mut Journal,
        deletion: Deletion,
        exists: bool,
        done: &mut Done,
    ) -> Result<(), DriveError> {
        match deletion {
            Deletion::Remove { id, .. } => done.removed += u64::from(self.take(journal, id)?),
            Deletion::Mark { marker, create } if exists || create => {
                self.apply(journal, Version::DeleteMarker(marker), None)?;
                done.marked += 1;
            }
            Deletion::Mark { .. } => return Err(DriveError::FileNotFound),
            Deletion::ExpireRestored { id } => {
                if let Some(unused) = self.expire(journal, id)? {
                    done.restores += 1;
                    done.expired.extend(unused);
                }
            }
        }
        Ok(())
    }

    fn delete_object(&self, volume: &str, request: ObjectDeletions, cancel: &AtomicBool) -> Result<(), DriveError> {
        let at = Location::new(volume, &request.path);
        let object = self.object(at)?;
        let stored = self.journal(&self.record_of(&object)?)?;
        let exists = stored.is_some();
        let mut journal = stored.unwrap_or_default();
        let before = directories(&journal);
        let mut done = Done::default();
        for deletion in request.deletions {
            self.delete_from(&mut journal, deletion, exists, &mut done)?;
        }
        if done.removed + done.marked + done.restores == 0 {
            return Ok(());
        }
        let flush = Flush {
            contents: true,
            directory: true,
        };
        let change = Change {
            journal,
            before,
            restore: None,
            expired: done.expired,
            flush,
        };
        self.settle(&object, change, cancel)?;
        self.count_deletes(done.removed);
        self.count_writes(volume, done.marked);
        Ok(())
    }

    pub(crate) fn delete_objects(
        &self,
        volume: &str,
        objects: Vec<ObjectDeletions>,
        cancel: &AtomicBool,
    ) -> Vec<Result<(), DriveError>> {
        objects.into_iter().map(|request| self.delete_object(volume, request, cancel)).collect()
    }
}
