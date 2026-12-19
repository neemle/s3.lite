//! Removing versions: the record changes first, the data goes after.

use crate::drive::V1Drive;
use crate::errors::from_metadata;
use crate::records::{Form, Held, Object, absent, alive, directories, dropped};
use crate::tier::Tiered;
use crate::write::Flush;
use s3lite_stored_model::{
    DataDirectory, DeleteMarker, Deletion, DriveError, Journal, Location, NewVersion, ObjectDeletions, Version,
    VersionId,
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
    restore: Option<DataDirectory>,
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
        let held = journal.inline.clone();
        self.formats.metadata.remove(journal, id).map_err(from_metadata)?;
        self.formats.metadata.keep_readable_inline(journal, &held, None);
        if let Some(free) = free {
            self.remember(journal, &old, free)?;
        }
        Ok(true)
    }

    /// Stores what is left of a record, then moves the data no version needs.
    fn settle(&self, object: &Object<'_>, change: Change, cancel: &AtomicBool) -> Result<(), DriveError> {
        let emptied = change.journal.versions.is_empty();
        if emptied {
            let record = self.record_of(object)?;
            alive(cancel)?;
            self.discard(&record, false)?;
        } else {
            self.replace_record(object, &change.journal, change.flush, cancel)?;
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
        let held = self.held(&object)?.ok_or_else(|| absent(id))?;
        if held.form == Form::File {
            return self.remove_oldest(&object);
        }
        let mut journal = held.journal;
        let before = directories(&journal);
        if !self.take(&mut journal, id, free)? {
            return Err(DriveError::VersionNotFound);
        }
        if let Some(data) = restore {
            self.restore(&object, &data, before, cancel)?;
            self.take_back_write(at.volume);
            return Ok(());
        }
        let change = Change {
            journal,
            before,
            expired: Vec::new(),
            flush: RECORD,
        };
        self.settle(&object, change, cancel)?;
        self.count_deletes(1);
        Ok(())
    }

    fn mark_one(&self, at: Location<'_>, marking: Marking, cancel: &AtomicBool) -> Result<(), DriveError> {
        let Marking { marker, create, free } = marking;
        let object = self.object(at)?;
        // A record that cannot be read is not replaced by a deletion.
        match self.held(&object)? {
            None if !create => return Err(absent(marker.id)),
            Some(held) if held.form != Form::Current => {
                return self.mark_converted(&object, held, (marker, free), cancel);
            }
            _ => {}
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
        let held = self.held(&object)?.ok_or_else(|| absent(id))?;
        let mut journal = held.journal;
        let before = directories(&journal);
        let expired = match change(&mut journal)? {
            Tiered::Missing => return Err(DriveError::VersionNotFound),
            Tiered::Unchanged => return Ok(()),
            Tiered::Changed(expired) => expired,
        };
        let change = Change {
            journal,
            before,
            expired,
            flush: RECORD,
        };
        self.settle(&object, change, cancel)
    }

    /// Removes an object that has only a record of the oldest form, with all that it holds: there is no version of it to
    /// take out by itself.
    fn remove_oldest(&self, object: &Object<'_>) -> Result<(), DriveError> {
        self.discard(&object.directory(), false)?;
        self.prune_above(&object.directory(), &object.volume);
        Ok(())
    }

    /// Whether the record of the object is of the oldest form, which holds no restored copy.
    fn holds_oldest(&self, at: Location<'_>) -> Result<bool, DriveError> {
        let object = self.object(at)?;
        Ok(matches!(
            self.raw(&object.volume, at.path)?,
            Some((_, Form::Text | Form::File))
        ))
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
                if self.holds_oldest(at)? {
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

    /// The journal a request starts from; `None` when the request removed a file of the oldest form, which is all it did.
    fn start_from(
        &self,
        object: &Object<'_>,
        stored: Option<Held>,
        deletions: &[Deletion],
    ) -> Result<Option<Journal>, DriveError> {
        let marks = deletions.iter().any(|deletion| matches!(deletion, Deletion::Mark { .. }));
        if stored.as_ref().is_some_and(|held| held.form == Form::File) {
            // only the removal of a version takes the whole file; a request that moves to a tier or ends a restore
            // leaves the object as it is
            let removes = deletions.iter().any(|deletion| matches!(deletion, Deletion::Remove { .. }));
            if !marks {
                if removes {
                    self.remove_oldest(object)?;
                }
                return Ok(None);
            }
            self.adopt_oldest(object)?;
        }
        Ok(Some(stored.map(|held| held.journal).unwrap_or_default()))
    }

    fn delete_object(&self, volume: &str, request: ObjectDeletions, cancel: &AtomicBool) -> Result<(), DriveError> {
        let at = Location::new(volume, &request.path);
        let object = self.object(at)?;
        let stored = self.held(&object)?;
        let creates = |deletion: &Deletion| matches!(deletion, Deletion::Mark { create: true, .. });
        if stored.is_none() && !request.deletions.iter().any(creates) {
            return Err(DriveError::FileNotFound);
        }
        let Some(mut journal) = self.start_from(&object, stored, &request.deletions)? else {
            return Ok(());
        };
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
        objects
            .into_iter()
            .map(|request| self.delete_object(volume, request, cancel))
            .collect()
    }
}
