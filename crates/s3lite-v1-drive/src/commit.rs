//! Committing a staged upload into an object, in the order of node 1C section 1: the merged record is staged, the data
//! directory is renamed in, the previous record is kept beside the replaced data, and the rename of the record is the
//! commit point.

use crate::convert::Pending;
use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Form, Object, alive, directories, dropped};
use s3lite_stored_model::{DataDirectory, DriveError, Journal, SystemPlace, UploadCommit, Version, VersionId};
use std::path::PathBuf;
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
    let held = journal
        .find(id)
        .filter(|entry| !entry.flags.inline_data && entry.flags.data_on_drive);
    let held = held.filter(|entry| !matches!(&entry.version, Version::Object(object) if object.size == 0));
    held.and_then(|entry| entry.version.data_dir())
}

/// What an object held before a commit.
struct Before {
    /// The record as it lay, which the replaced data keeps a copy of.
    record: Option<Vec<u8>>,
    journal: Journal,
    /// The files of the first servers the converted directory is to get a second name of.
    parts: Vec<String>,
}

impl Before {
    /// An object without a record to start from.
    fn bare(parts: Vec<String>) -> Self {
        Self {
            record: None,
            journal: Journal::default(),
            parts,
        }
    }
}

impl V1Drive {
    /// What the object holds, whichever form it lies in. A record that cannot be read is the only account of its
    /// versions: it is refused, and only a heal, which writes the object again from the other drives, drops it.
    fn before(&self, object: &Object<'_>, healing: bool) -> Result<Before, DriveError> {
        if self
            .raw(&object.volume, object.at.path)?
            .is_some_and(|(_, form)| form == Form::File)
        {
            self.adopt_oldest(object)?;
        }
        let raw = self.raw(&object.volume, object.at.path)?;
        let current = raw.as_ref().is_some_and(|(_, form)| *form == Form::Current);
        let parts = if current || !self.first_layout()? {
            Vec::new()
        } else {
            self.legacy_files(object, raw.is_some())?
        };
        let Some((bytes, form)) = raw else {
            return Ok(Before::bare(parts));
        };
        match self.read_form(&bytes, form, true) {
            Ok(journal) => Ok(Before {
                record: Some(bytes),
                journal,
                parts,
            }),
            Err(_) if healing => Ok(Before::bare(Vec::new())),
            Err(_) => Err(DriveError::FileCorrupt),
        }
    }

    fn move_data(
        &self,
        (staged, object): (&Object<'_>, &Object<'_>),
        data: &DataDirectory,
        healing: bool,
        pending: &mut Pending,
    ) -> Result<(), DriveError> {
        let from = self.data_directory(&staged.volume, staged.at.path, data)?;
        let to = self.data_directory(&object.volume, object.at.path, data)?;
        let (from, to): (PathBuf, PathBuf) = from.zip(to).ok_or(DriveError::InvalidArgument)?;
        found(self.files.info(&from))?.ok_or(DriveError::FileNotFound)?;
        // data that is there is replaced file by file: the path the record names never lacks its parts, and what a
        // heal has replaced is of the version the record names, as what it replaces was
        if healing && found(self.files.info(&to))?.is_some() {
            return self.replace_files(&from, &to);
        }
        self.make_parent(&to)?;
        self.files.rename(&from, &to).map_err(|error| from_io(&error))?;
        pending.installed = Some((from, to));
        Ok(())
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

    /// Everything of a commit after the object has been looked at; what it changes before the record is published is
    /// noted in `pending`.
    fn take_in(
        &self,
        commit: UploadCommit<'_>,
        before: Before,
        cancel: &AtomicBool,
        pending: &mut Pending,
    ) -> Result<Option<DataDirectory>, DriveError> {
        let staged = self.object(commit.staged)?;
        let object = self.object(commit.object)?;
        let record = self.record_of(&object)?;
        let Before {
            record: previous,
            mut journal,
            parts,
        } = before;
        let held = directories(&journal);
        let (healing, volume) = (commit.healing, commit.object.volume);
        let data = self.merge(&mut journal, commit)?;
        let staged_record = self.record_of(&staged)?;
        self.stage(&staged_record, &self.encode(&journal)?, true)?;
        // nothing is changed for a call that is abandoned
        alive(cancel)?;
        self.link_parts(&object, &parts, pending)?;
        if let Some(data) = data {
            self.move_data((&staged, &object), &data, healing, pending)?;
        }
        let unused = dropped(held, &journal).into_iter().filter(|_| !healing).collect();
        let replaced = self.keep_previous(&object, unused, previous)?;
        self.make_parent(&record)?;
        self.publish(&staged_record, &record, cancel)?;
        self.finish(&staged, &object, &parts);
        if healing {
            self.drop_converted(&object, &journal);
        }
        self.count_writes(volume, 1);
        Ok(replaced)
    }

    /// After the record is published: the first names of the parts go, and so does the staging directory.
    fn finish(&self, staged: &Object<'_>, object: &Object<'_>, parts: &[String]) {
        for name in parts {
            let _ = self.files.remove_file(&object.directory().join(name));
        }
        self.drop_staging(staged);
    }

    /// Merges the version of a commit into the journal; the data directory it brings, when it has data of its own.
    fn merge(&self, journal: &mut Journal, commit: UploadCommit<'_>) -> Result<Option<DataDirectory>, DriveError> {
        let (id, inline) = (commit.version.id(), commit.inline.is_some());
        self.keep_remote(journal, id, overwritten(&commit))?;
        self.apply(journal, commit.version, commit.inline)?;
        Ok(arriving(journal, id).filter(|_| !inline))
    }

    fn commit_into(&self, commit: UploadCommit<'_>, cancel: &AtomicBool) -> Result<Option<DataDirectory>, DriveError> {
        alive(cancel)?;
        let object = self.object(commit.object)?;
        let before = self.before(&object, commit.healing)?;
        let mut pending = Pending::default();
        let answer = self.take_in(commit, before, cancel, &mut pending);
        if answer.is_err() {
            self.roll_back(pending);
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
