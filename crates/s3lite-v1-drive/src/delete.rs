//! Removing versions: the record changes first, the data goes after.

use crate::drive::V1Drive;
use crate::errors::{from_io, from_metadata};
use crate::records::{Object, absent, alive, directories, dropped, oldest_form};
use crate::tier::Tiered;
use crate::write::Flush;
use s3lite_stored_model::{
    DataDirId, DataDirectory, DeleteMarker, Deletion, DriveError, Journal, Location, NewVersion, ObjectDeletions,
    ObjectFile, Version, VersionId,
};
use std::sync::atomic::AtomicBool;

const RECORD: Flush = Flush {
    contents: true,
    directory: false,
};

const RECORD_AND_DIRECTORY: Flush = Flush {
    contents: true,
    directory: true,
};

/// A version to remove by itself.
struct Unwanted {
    id: VersionId,
    restore: Option<DataDirId>,
    free: Option<VersionId>,
}

/// A delete marker to add.
struct Marking {
    marker: DeleteMarker,
    create: bool,
    free: Option<VersionId>,
}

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
    tiered: u64,
    expired: Vec<DataDirectory>,
}

impl V1Drive {
    /// Removes a version; `false` when the journal has none of that identity.
    fn take(&self, journal: &mut Journal, id: VersionId, free: Option<VersionId>) -> Result<bool, DriveError> {
        let Some(old) = journal.find(id).map(|entry| entry.version.clone()) else {
            return Ok(false);
        };
        self.formats.metadata.remove(journal, id).map_err(from_metadata)?;
        if let Some(free) = free {
            self.remember(journal, &old, free)?;
        }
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

    fn remove_one(&self, at: Location<'_>, unwanted: Unwanted, cancel: &AtomicBool) -> Result<(), DriveError> {
        let Unwanted { id, restore, free } = unwanted;
        let object = self.object(at)?;
        let journal = self.journal(&self.record_of(&object)?)?;
        let mut journal = journal.ok_or_else(|| absent(id))?;
        let before = directories(&journal);
        if !self.take(&mut journal, id, free)? {
            return Err(DriveError::VersionNotFound);
        }
        let restored = journal.versions.is_empty() && restore.is_some();
        let change = Change {
            journal,
            before,
            restore,
            expired: Vec::new(),
            flush: RECORD,
        };
        self.settle(&object, change, cancel)?;
        if restored {
            self.take_back_write(at.volume);
        } else {
            self.count_deletes(1);
        }
        Ok(())
    }

    fn mark_one(&self, at: Location<'_>, marking: Marking, cancel: &AtomicBool) -> Result<(), DriveError> {
        let Marking { marker, create, free } = marking;
        let object = self.object(at)?;
        // A record that cannot be read is not replaced by a deletion.
        if self.journal(&self.record_of(&object)?)?.is_none() && !create {
            return Err(absent(marker.id));
        }
        let write = NewVersion {
            version: Version::DeleteMarker(marker),
            inline: None,
            first: false,
        };
        let unused = self.add_version(at, write, free, cancel)?;
        self.discard_data(&object, &unused);
        Ok(())
    }

    /// Changes one version whose data is on a tier.
    fn tier_one(
        &self,
        at: Location<'_>,
        id: VersionId,
        change: impl FnOnce(&mut Journal) -> Result<Tiered, DriveError>,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        let object = self.object(at)?;
        let journal = self.journal(&self.record_of(&object)?)?;
        let mut journal = journal.ok_or_else(|| absent(id))?;
        let before = directories(&journal);
        let expired = match change(&mut journal)? {
            Tiered::Missing => return Err(DriveError::VersionNotFound),
            Tiered::Unchanged => return Ok(()),
            Tiered::Changed(expired) => expired,
        };
        let change = Change {
            journal,
            before,
            restore: None,
            expired,
            flush: RECORD,
        };
        self.settle(&object, change, cancel)
    }

    /// Whether the object is known only by a record of another form, which holds no restored copy.
    fn older_form(&self, at: Location<'_>) -> Result<bool, DriveError> {
        let object = self.object(at)?;
        let Some(bytes) = self.load(&self.record_of(&object)?)? else {
            return self.has_oldest(&object);
        };
        Ok(oldest_form(&bytes))
    }

    pub(crate) fn remove_version(
        &self,
        at: Location<'_>,
        deletion: Deletion,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        match deletion {
            Deletion::Remove {
                id,
                restore,
                free_version: free,
            } => self.remove_one(at, Unwanted { id, restore, free }, cancel),
            Deletion::Mark {
                marker,
                create,
                free_version: free,
            } => self.mark_one(at, Marking { marker, create, free }, cancel),
            Deletion::Transition { id, system } => {
                self.tier_one(at, id, |journal| self.transit(journal, id, system), cancel)
            }
            Deletion::ExpireRestored { id } => {
                if self.older_form(at)? {
                    return Ok(());
                }
                self.tier_one(at, id, |journal| self.expire(journal, id), cancel)
            }
        }
    }

    /// Applies one deletion to a journal; a missing version is ignored unless a marker is added.
    fn delete_from(&self, journal: &mut Journal, deletion: Deletion, done: &mut Done) -> Result<(), DriveError> {
        let tiered = match deletion {
            Deletion::Remove { id, free_version, .. } => {
                done.removed += u64::from(self.take(journal, id, free_version)?);
                return Ok(());
            }
            Deletion::Mark {
                marker, free_version, ..
            } => {
                self.keep_remote(journal, marker.id, free_version)?;
                self.apply(journal, Version::DeleteMarker(marker), None)?;
                done.marked += 1;
                return Ok(());
            }
            Deletion::Transition { id, system } => self.transit(journal, id, system)?,
            Deletion::ExpireRestored { id } => self.expire(journal, id)?,
        };
        if let Tiered::Changed(unused) = tiered {
            done.tiered += 1;
            done.expired.extend(unused);
        }
        Ok(())
    }

    fn delete_object(&self, volume: &str, request: ObjectDeletions, cancel: &AtomicBool) -> Result<(), DriveError> {
        let at = Location::new(volume, &request.path);
        let object = self.object(at)?;
        let stored = self.journal(&self.record_of(&object)?)?;
        let creates = |deletion: &Deletion| matches!(deletion, Deletion::Mark { create: true, .. });
        if stored.is_none() && !request.deletions.iter().any(creates) {
            return Err(DriveError::FileNotFound);
        }
        let mut journal = stored.unwrap_or_default();
        let before = directories(&journal);
        let mut done = Done::default();
        for deletion in request.deletions {
            self.delete_from(&mut journal, deletion, &mut done)?;
        }
        if done.removed + done.marked + done.tiered == 0 {
            return Ok(());
        }
        let change = Change {
            journal,
            before,
            restore: None,
            expired: done.expired,
            flush: RECORD_AND_DIRECTORY,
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
