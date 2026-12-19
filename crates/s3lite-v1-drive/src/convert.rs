//! What a commit over an object of the first servers changes before its record is published: second names for the
//! parts, data put aside for a heal, the data directory moved in. Each is noted so that a commit that fails puts it back.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Object, directories};
use s3lite_stored_model::{DriveError, Journal, ObjectFile, PartHome, StoredEntry, SystemPlace};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// What a commit has changed so far, each change in a way that can be put back until the record is published.
#[derive(Default)]
pub(crate) struct Pending {
    /// The converted directory, when the commit made it.
    pub(crate) made: Option<PathBuf>,
    /// The second names given to parts in it.
    pub(crate) linked: Vec<PathBuf>,
    /// Directories put aside for a heal, and where they were.
    pub(crate) aside: Vec<(PathBuf, PathBuf)>,
    /// The staged data directory renamed into place, and where it came from.
    pub(crate) installed: Option<(PathBuf, PathBuf)>,
}

impl V1Drive {
    /// An object that has only a record of the oldest form is made a record that holds its text, as the first step of
    /// whatever is done to it next.
    pub(crate) fn adopt_oldest(&self, object: &Object<'_>) -> Result<(), DriveError> {
        let oldest = self.file_of(&object.volume, object.at.path, ObjectFile::OldestRecord)?;
        match self.files.rename(&oldest, &self.record_of(object)?) {
            Ok(()) if self.settings.global_sync => Ok(self.files.sync_file_systems()),
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(from_io(&error)),
        }
    }

    /// The files of the first servers that an object has: its parts. They get a second name under the converted
    /// directory, where the legacy version that stands for them reads them.
    /// The directory of an object that has a record is there: a listing that finds nothing is an error then, not an
    /// object without parts.
    pub(crate) fn legacy_files(&self, object: &Object<'_>, recorded: bool) -> Result<Vec<String>, DriveError> {
        let listing = self.files.entries(&object.directory());
        let entries = if recorded {
            listing.map_err(|error| from_io(&error))?
        } else {
            found(listing)?.unwrap_or_default()
        };
        let files = entries.into_iter().filter(|entry| !entry.directory);
        let layout = &self.formats.layout;
        Ok(files
            .map(|entry| entry.name)
            .filter(|name| layout.entry(name) == StoredEntry::DataFile)
            .collect())
    }

    pub(crate) fn converted_directory(&self, object: &Object<'_>) -> Result<PathBuf, DriveError> {
        let first = self.file_of(&object.volume, object.at.path, ObjectFile::Part(PartHome::Converted, 1))?;
        Ok(first.parent().map(Path::to_path_buf).unwrap_or(first))
    }

    /// Gives a file a second name; one that is there already is the one of an earlier try.
    pub(crate) fn link_file(&self, from: &Path, to: &Path) -> Result<bool, DriveError> {
        match self.files.hard_link(from, to) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(from_io(&error)),
        }
    }

    /// The parts get their second names in the converted directory while the record still names the first ones: an
    /// object that is interrupted reads by either, and what a try left is taken up by the next.
    pub(crate) fn link_parts(
        &self,
        object: &Object<'_>,
        names: &[String],
        pending: &mut Pending,
    ) -> Result<(), DriveError> {
        if names.is_empty() {
            return Ok(());
        }
        let converted = self.converted_directory(object)?;
        if found(self.files.info(&converted))?.is_none() {
            pending.made = Some(converted.clone());
        }
        self.files.make_dirs(&converted).map_err(|error| from_io(&error))?;
        for name in names {
            let second = converted.join(name);
            if self.link_file(&object.directory().join(name), &second)? {
                pending.linked.push(second);
            }
        }
        Ok(())
    }

    /// Puts a path aside in the trash, where it stays until the record that does without it is published.
    pub(crate) fn put_aside(&self, path: &Path, pending: &mut Pending) -> Result<(), DriveError> {
        if found(self.files.info(path))?.is_none() {
            return Ok(());
        }
        let entry = self.system(SystemPlace::TrashEntry(Uuid::new_v4().into_bytes()));
        self.make_parent(&entry)?;
        self.files.rename(path, &entry).map_err(|error| from_io(&error))?;
        pending.aside.push((path.to_path_buf(), entry));
        Ok(())
    }

    /// Puts back what a commit that failed had changed; each step is undone as far as it can be.
    pub(crate) fn roll_back(&self, pending: Pending) {
        if let Some((from, to)) = pending.installed {
            let _ = self.files.rename(&to, &from);
        }
        for (home, entry) in pending.aside.into_iter().rev() {
            let _ = self.files.rename(&entry, &home);
        }
        for second in pending.linked {
            let _ = self.files.remove_file(&second);
        }
        if let Some(converted) = pending.made {
            let _ = self.files.remove_dir(&converted);
        }
    }

    /// A heal brings data that is already there, damaged: it is put aside, with the converted data when no version of
    /// the record to be published names that any more, and stays there until the record is.
    pub(crate) fn make_way(
        &self,
        object: &Object<'_>,
        to: &Path,
        journal: &Journal,
        pending: &mut Pending,
    ) -> Result<(), DriveError> {
        let converted = self.converted_directory(object)?;
        let named = directories(journal).into_iter().filter_map(|data| {
            self.data_directory(&object.volume, object.at.path, &data)
                .ok()
                .flatten()
        });
        if !named.into_iter().any(|directory| directory == converted) {
            self.put_aside(&converted, pending)?;
        }
        self.put_aside(to, pending)
    }
}
