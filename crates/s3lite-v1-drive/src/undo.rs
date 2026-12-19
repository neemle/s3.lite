//! Taking a commit back, and adding a marker to an object whose record is of the oldest form: the two things a delete
//! does that start from the record as it lay before.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Form, Held, Object, alive, directories, dropped, oldest_form};
use crate::write::Flush;
use s3lite_stored_model::{DataDirectory, DeleteMarker, DriveError, StoredEntry, Version, VersionId};
use std::path::Path;
use std::sync::atomic::AtomicBool;

const RECORD_AND_DIRECTORY: Flush = Flush {
    contents: true,
    directory: true,
};

impl V1Drive {
    /// Gives the parts a converted directory holds their first names again, where the record of the first form names
    /// them; both names are valid until the converted directory goes.
    pub(crate) fn return_parts(&self, object: &Object<'_>, directory: &Path, backup: &Path) -> Result<(), DriveError> {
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
    pub(crate) fn restore(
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
        self.files
            .rename(&backup, &self.record_of(object)?)
            .map_err(|error| from_io(&error))?;
        let kept_dirs = directories(&kept);
        self.discard_data(object, &dropped(current, &kept));
        // the directory the record was kept in goes too, when what it has come back to names none of it
        if !kept_dirs.contains(data) {
            self.discard_data(object, std::slice::from_ref(data));
        }
        Ok(())
    }

    /// Adds a delete marker to an object whose record is of the oldest form: the record is read as it is and keeps its
    /// version, which the marker joins.
    pub(crate) fn mark_converted(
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
}
