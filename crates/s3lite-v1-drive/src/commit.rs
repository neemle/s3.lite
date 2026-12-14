//! Committing a staged upload into an object, in the order of node 1C section 1: the merged record is staged, the data
//! directory is renamed in, the previous record is kept beside the replaced data, and the rename of the record is the
//! commit point.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Object, directories, dropped, oldest_form};
use s3lite_stored_model::{
    DataDirectory, DriveError, Journal, ObjectFile, PartHome, SystemPlace, UploadCommit, Version, VersionId,
};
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

impl V1Drive {
    pub(crate) fn has_oldest(&self, object: &Object<'_>) -> Result<bool, DriveError> {
        let oldest = self.file_of(&object.volume, object.at.path, ObjectFile::OldestRecord)?;
        Ok(found(self.files.info(&oldest))?.is_some())
    }

    /// An object that has only its record of the oldest form is converted by the reader of that form, not here.
    fn refuse_oldest(&self, object: &Object<'_>) -> Result<(), DriveError> {
        let present = found(self.files.info(&self.record_of(object)?))?.is_some();
        if !present && self.has_oldest(object)? {
            return Err(DriveError::OlderForm);
        }
        Ok(())
    }

    /// A heal brings data that is already there, damaged; that goes first, with the data of a converted entry.
    fn make_way(&self, object: &Object<'_>, to: &Path) -> Result<(), DriveError> {
        let home = ObjectFile::Part(PartHome::Converted, 1);
        let converted = self.file_of(&object.volume, object.at.path, home)?;
        self.discard(converted.parent().unwrap_or(&converted), false)?;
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
            match (&data, &previous) {
                (DataDirectory::Id(id), Some(previous)) => {
                    let backup = self.file_of(&object.volume, object.at.path, ObjectFile::RecordBackup(*id))?;
                    self.stage(&backup, previous, true)?;
                }
                _ if found(self.files.info(&directory))?.is_none() => continue,
                _ => {}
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

    fn take_in(&self, commit: UploadCommit<'_>, cancel: &AtomicBool) -> Result<Option<DataDirectory>, DriveError> {
        let staged = self.object(commit.staged)?;
        let object = self.object(commit.object)?;
        self.refuse_oldest(&object)?;
        let record = self.record_of(&object)?;
        let (previous, mut journal) = self.current(&record)?;
        if previous.as_deref().is_some_and(oldest_form) {
            return Err(DriveError::OlderForm);
        }
        let before = directories(&journal);
        let (id, healing, inline) = (commit.version.id(), commit.healing, commit.inline.is_some());
        self.keep_remote(&mut journal, id, overwritten(&commit))?;
        self.apply(&mut journal, commit.version, commit.inline)?;
        let data = arriving(&journal, id).filter(|_| !inline);
        let staged_record = self.record_of(&staged)?;
        self.stage(&staged_record, &self.encode(&journal)?, true)?;
        if let Some(data) = data {
            self.move_data(&staged, &object, &data, healing)?;
        }
        let unused = dropped(before, &journal).into_iter().filter(|_| !healing).collect();
        let replaced = self.keep_previous(&object, unused, previous)?;
        self.make_parent(&record)?;
        self.publish(&staged_record, &record, cancel)?;
        self.drop_staging(&staged);
        self.count_writes(commit.object.volume, 1);
        Ok(replaced)
    }

    /// The flush of all file systems follows every commit, also a failed one.
    pub(crate) fn commit(
        &self,
        commit: UploadCommit<'_>,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError> {
        let answer = self.take_in(commit, cancel);
        if self.settings.global_sync {
            self.files.sync_file_systems();
        }
        answer
    }
}
