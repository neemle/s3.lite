//! Removing versions: the record changes first, the data goes after.

use crate::drive::V1Drive;
use crate::errors::{found, from_io, from_metadata};
use crate::records::{Form, Held, Object, absent, alive, directories, dropped, oldest_form};
use crate::tier::Tiered;
use crate::write::Flush;
use s3lite_stored_model::{
    DataDirectory, DeleteMarker, Deletion, StoredEntry, DriveError, Journal, Location, NewVersion, ObjectDeletions, Version,
    VersionId,
};
use std::path::Path;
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
        self.formats.metadata.keep_readable_inline(journal, &held);
        if let Some(free) = free {
            self.remember(journal, &old, free)?;
        }
        Ok(true)
    }

    /// Gives the parts a converted directory holds their first names again, where the record of the first form names
    /// them; both names are valid until the converted directory goes.
    fn return_parts(&self, object: &Object<'_>, directory: &Path, backup: &Path) -> Result<(), DriveError> {
        let entries = found(self.files.entries(directory))?.unwrap_or_default();
        let layout = &self.formats.layout;
        for entry in entries.iter().filter(|entry| !entry.directory) {
            let kept = layout.entry(&entry.name) == StoredEntry::DataFile;
            if kept && Some(entry.name.as_str()) != backup.file_name().and_then(|name| name.to_str()) {
                self.link_file(&directory.join(&entry.name), &object.directory().join(&entry.name))?;
            }
        }
        Ok(())
    }

    /// Takes a commit back: the record it kept in the data directory it replaced comes back exactly as it was, with the
    /// parts of the first form it names, and the data the commit brought goes. Nothing is changed when the kept record
    /// cannot be read.
    fn restore(
        &self,
        object: &Object<'_>,
        data: &DataDirectory,
        current: Vec<DataDirectory>,
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        alive(cancel)?;
        let backup = self.backup_of(object, data)?.ok_or(DriveError::InvalidArgument)?;
        let bytes = self.load(&backup)?.ok_or(DriveError::FileNotFound)?;
        let text = oldest_form(&bytes);
        let kept = self.read_form(&bytes, if text { Form::Text } else { Form::Current }, false)?;
        if text && let Some(directory) = self.data_directory(&object.volume, object.at.path, data)? {
            self.return_parts(object, &directory, &backup)?;
        }
        alive(cancel)?;
        self.files.rename(&backup, &self.record_of(object)?).map_err(|error| from_io(&error))?;
        let kept_dirs = directories(&kept);
        self.discard_data(object, &dropped(current, &kept));
        // the directory the record was kept in goes too, when what it has come back to names none of it
        if !kept_dirs.contains(data) {
            self.discard_data(object, std::slice::from_ref(data));
        }
        Ok(())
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
            Some(held) if held.form == Form::File && !create => return self.remove_oldest(&object),
            Some(held) if held.form != Form::Current => return self.mark_converted(&object, held, (marker, free), cancel),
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

    /// Adds a delete marker to an object whose record is of the oldest form: the record is read as it is and keeps its
    /// version, which the marker joins.
    fn mark_converted(
        &self,
        object: &Object<'_>,
        held: Held,
        (marker, free): (DeleteMarker, Option<VersionId>),
        cancel: &AtomicBool,
    ) -> Result<(), DriveError> {
        if held.form == Form::File {
            self.adopt_oldest(object)?;
        }
        let mut journal = held.journal;
        self.keep_remote(&mut journal, marker.id, free)?;
        self.apply(&mut journal, Version::DeleteMarker(marker), None)?;
        self.replace_record(object, &journal, RECORD_AND_DIRECTORY, cancel)?;
        self.count_writes(&object.at.volume, 1);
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
        Ok(matches!(self.raw(&object.volume, at.path)?, Some((_, Form::Text | Form::File))))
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

    fn delete_object(&self, volume: &str, request: ObjectDeletions, cancel: &AtomicBool) -> Result<(), DriveError> {
        let at = Location::new(volume, &request.path);
        let object = self.object(at)?;
        let stored = self.held(&object)?;
        let creates = |deletion: &Deletion| matches!(deletion, Deletion::Mark { create: true, .. });
        if stored.is_none() && !request.deletions.iter().any(creates) {
            return Err(DriveError::FileNotFound);
        }
        let marks = request.deletions.iter().any(|deletion| matches!(deletion, Deletion::Mark { .. }));
        if stored.as_ref().is_some_and(|held| held.form == Form::File) {
            if !marks {
                return self.remove_oldest(&object);
            }
            self.adopt_oldest(&object)?;
        }
        let mut journal = stored.map(|held| held.journal).unwrap_or_default();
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
        objects.into_iter().map(|request| self.delete_object(volume, request, cancel)).collect()
    }
}
