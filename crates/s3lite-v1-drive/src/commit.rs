//! Committing a staged upload into an object, in the order of node 1C section 1: the merged record is staged, the data
//! directory is renamed in, the previous record is kept beside the replaced data, and the rename of the record is the
//! commit point.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Form, Object, alive, directories, dropped};
use s3lite_stored_model::{
    DataDirectory, DriveError, Journal, ObjectFile, PartHome, StoredEntry, SystemPlace, UploadCommit, Version,
    VersionId,
};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Whether a restore header says that the copy-back is complete.
fn ended(value: &[u8]) -> bool {
    let first = value.split(|byte| *byte == b',').next().unwrap_or_default();
    let mut pair = first.splitn(2, |byte| *byte == b'=');
    let name = pair.next().unwrap_or_default().trim_ascii();
    let state = pair.next().unwrap_or_default();
    name == b"ongoing-request" && matches!(state, b"false" | b"\"false\"")
}

/// Whether the version is the copy of a remote object brought back.
fn copied_back(version: &Version) -> bool {
    let Version::Object(object) = version else {
        return false;
    };
    let mut user = object.user.iter().flatten();
    user.any(|(key, value)| key.eq_ignore_ascii_case(b"x-amz-restore") && ended(value))
}

/// The free version a commit keeps: only an overwrite of the null version may lose a remote object unasked.
fn overwritten(commit: &UploadCommit<'_>) -> Option<VersionId> {
    let unnamed = commit.version.id().0 == [0; 16];
    let kept = unnamed && !commit.healing && !copied_back(&commit.version);
    commit.free_version.filter(|_| kept)
}

/// The data directory a commit moves: that of a version with data of its own on this drive.
fn arriving(journal: &Journal, id: VersionId) -> Option<DataDirectory> {
    let held = journal.find(id).filter(|entry| !entry.flags.inline_data && entry.flags.data_on_drive);
    let held = held.filter(|entry| !matches!(&entry.version, Version::Object(object) if object.size == 0));
    held.and_then(|entry| entry.version.data_dir())
}

/// What an object held before a commit.
struct Before {
    /// The record as it lay, which the replaced data keeps a copy of.
    record: Option<Vec<u8>>,
    journal: Journal,
    /// The files of the first servers that were moved into the converted directory.
    moved: Vec<String>,
}

impl V1Drive {
    /// An object that has only a record of the oldest form is made a record that holds its text, as the first step of
    /// whatever is done to it next.
    fn adopt_oldest(&self, object: &Object<'_>) -> Result<(), DriveError> {
        let oldest = self.file_of(&object.volume, object.at.path, ObjectFile::OldestRecord)?;
        match self.files.rename(&oldest, &self.record_of(object)?) {
            Ok(()) if self.settings.global_sync => Ok(self.files.sync_file_systems()),
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(from_io(&error)),
        }
    }

    /// The files of the first servers that an object has: its parts. They go under the converted directory, where the
    /// legacy version that stands for them reads them.
    fn legacy_files(&self, object: &Object<'_>) -> Result<Vec<String>, DriveError> {
        let entries = found(self.files.entries(&object.directory()))?.unwrap_or_default();
        let files = entries.into_iter().filter(|entry| !entry.directory);
        let layout = &self.formats.layout;
        Ok(files.map(|entry| entry.name).filter(|name| layout.entry(name) == StoredEntry::DataFile).collect())
    }

    fn converted_directory(&self, object: &Object<'_>) -> Result<PathBuf, DriveError> {
        let first = self.file_of(&object.volume, object.at.path, ObjectFile::Part(PartHome::Converted, 1))?;
        Ok(first.parent().map(Path::to_path_buf).unwrap_or(first))
    }

    /// Moves the files into the converted directory; those moved are put back when one cannot be.
    fn preserve(&self, object: &Object<'_>, names: Vec<String>) -> Result<Vec<String>, DriveError> {
        if names.is_empty() {
            return Ok(names);
        }
        let converted = self.converted_directory(object)?;
        self.files.make_dirs(&converted).map_err(|error| from_io(&error))?;
        let mut moved = Vec::new();
        for name in names {
            let step = self.files.rename(&object.directory().join(&name), &converted.join(&name));
            if let Err(error) = step {
                self.move_back(object, &moved);
                return Err(from_io(&error));
            }
            moved.push(name);
        }
        Ok(moved)
    }

    /// Puts files that were moved into the converted directory back; what cannot be moved back stays where it is.
    fn move_back(&self, object: &Object<'_>, names: &[String]) {
        let Ok(converted) = self.converted_directory(object) else {
            return;
        };
        for name in names {
            let _ = self.files.rename(&converted.join(name), &object.directory().join(name));
        }
        let _ = self.files.remove_dir(&converted);
    }

    /// What the object holds, whichever form it lies in. A record that cannot be read is the only account of its
    /// versions: it is refused, and only a heal, which writes the object again from the other drives, drops it.
    fn before(&self, object: &Object<'_>, healing: bool) -> Result<Before, DriveError> {
        if self.raw(&object.volume, object.at.path)?.is_some_and(|(_, form)| form == Form::File) {
            self.adopt_oldest(object)?;
        }
        let raw = self.raw(&object.volume, object.at.path)?;
        let current = raw.as_ref().is_some_and(|(_, form)| *form == Form::Current);
        let names = if current || !self.first_layout()? { Vec::new() } else { self.legacy_files(object)? };
        let Some((bytes, form)) = raw else {
            let moved = self.preserve(object, names)?;
            return Ok(Before {
                record: None,
                journal: Journal::default(),
                moved,
            });
        };
        match self.read_form(&bytes, form, true) {
            Ok(journal) => Ok(Before {
                record: Some(bytes),
                journal,
                moved: self.preserve(object, names)?,
            }),
            Err(_) if healing => Ok(Before {
                record: None,
                journal: Journal::default(),
                moved: Vec::new(),
            }),
            Err(_) => Err(DriveError::FileCorrupt),
        }
    }

    /// A heal brings data that is already there, damaged; that goes first, with the data of a converted entry.
    fn make_way(&self, object: &Object<'_>, to: &Path) -> Result<(), DriveError> {
        let converted = self.converted_directory(object)?;
        self.discard(&converted, false)?;
        self.discard(to, false)
    }

    fn move_data(
        &self,
        staged: &Object<'_>,
        object: &Object<'_>,
        data: &DataDirectory,
        healing: bool,
    ) -> Result<(), DriveError> {
        let from = self.data_directory(&staged.volume, staged.at.path, data)?;
        let to = self.data_directory(&object.volume, object.at.path, data)?;
        let (from, to): (PathBuf, PathBuf) = from.zip(to).ok_or(DriveError::InvalidArgument)?;
        found(self.files.info(&from))?.ok_or(DriveError::FileNotFound)?;
        if healing {
            self.make_way(object, &to)?;
        }
        self.make_parent(&to)?;
        self.files.rename(&from, &to).map_err(|error| from_io(&error))
    }

    /// The replaced data directory, with the previous record copied into it: an upload is taken back by that copy, also
    /// when the replaced data was held with the record and the directory is only made for it.
    fn keep_previous(
        &self,
        object: &Object<'_>,
        replaced: Vec<DataDirectory>,
        previous: Option<Vec<u8>>,
    ) -> Result<Option<DataDirectory>, DriveError> {
        for data in replaced {
            let Some(directory) = self.data_directory(&object.volume, object.at.path, &data)? else {
                continue;
            };
            if let Some(previous) = &previous {
                let backup = self.backup_of(object, &data)?.ok_or(DriveError::InvalidArgument)?;
                self.stage(&backup, previous, true)?;
            } else if found(self.files.info(&directory))?.is_none() {
                continue;
            }
            return Ok(Some(data));
        }
        Ok(None)
    }

    /// The directory of an upload goes to the trash with all that is left in it; a staging directory only when
    /// nothing is.
    fn drop_staging(&self, staged: &Object<'_>) {
        let directory = staged.directory();
        if directory.starts_with(self.system(SystemPlace::Multipart)) {
            let _ = self.discard(&directory, false);
            self.prune_above(&directory, &staged.volume);
        } else {
            let _ = self.files.remove_dir(&directory);
        }
    }

    /// Everything of a commit after the object has been looked at.
    fn take_in(
        &self,
        commit: UploadCommit<'_>,
        before: Before,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError> {
        let staged = self.object(commit.staged)?;
        let object = self.object(commit.object)?;
        let record = self.record_of(&object)?;
        let Before {
            record: previous,
            mut journal,
            ..
        } = before;
        let held = directories(&journal);
        let (id, healing, inline) = (commit.version.id(), commit.healing, commit.inline.is_some());
        self.keep_remote(&mut journal, id, overwritten(&commit))?;
        self.apply(&mut journal, commit.version, commit.inline)?;
        let data = arriving(&journal, id).filter(|_| !inline);
        let staged_record = self.record_of(&staged)?;
        self.stage(&staged_record, &self.encode(&journal)?, true)?;
        // nothing is moved for a call that is abandoned: a heal would take the data that is there away first
        alive(cancel)?;
        if let Some(data) = data {
            self.move_data(&staged, &object, &data, healing)?;
        }
        let unused = dropped(held, &journal).into_iter().filter(|_| !healing).collect();
        let replaced = self.keep_previous(&object, unused, previous)?;
        self.make_parent(&record)?;
        self.publish(&staged_record, &record, cancel)?;
        self.drop_staging(&staged);
        self.count_writes(commit.object.volume, 1);
        Ok(replaced)
    }

    fn commit_into(
        &self,
        commit: UploadCommit<'_>,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError> {
        alive(cancel)?;
        let object = self.object(commit.object)?;
        let before = self.before(&object, commit.healing)?;
        let moved = before.moved.clone();
        let answer = self.take_in(commit, before, cancel);
        if answer.is_err() {
            self.move_back(&object, &moved);
        }
        answer
    }

    /// The flush of all file systems follows every commit, also a failed one.
    pub(crate) fn commit(
        &self,
        commit: UploadCommit<'_>,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError> {
        let answer = self.commit_into(commit, cancel);
        if self.settings.global_sync {
            self.files.sync_file_systems();
        }
        answer
    }
}
