//! Committing a staged upload into an object, in the order of node 1C section 1: the merged record is staged, the data
//! directory is renamed in, the previous record is kept beside the replaced data, and the rename of the record is the
//! commit point.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Object, directories, dropped};
use s3lite_stored_model::{DataDirectory, DriveError, ObjectFile, SystemPlace, UploadCommit};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

impl V1Drive {
    /// An object that has only its record of the oldest form is converted by the reader of that form, not here.
    fn refuse_oldest(&self, object: &Object<'_>) -> Result<(), DriveError> {
        let oldest = self.file_of(&object.volume, object.at.path, ObjectFile::OldestRecord)?;
        let present = found(self.files.info(&self.record_of(object)?))?.is_some();
        if !present && found(self.files.info(&oldest))?.is_some() {
            return Err(DriveError::OlderForm);
        }
        Ok(())
    }

    fn move_data(&self, staged: &Object<'_>, object: &Object<'_>, data: &DataDirectory) -> Result<(), DriveError> {
        let from = self.data_directory(&staged.volume, staged.at.path, data)?;
        let to = self.data_directory(&object.volume, object.at.path, data)?;
        let (from, to): (PathBuf, PathBuf) = from.zip(to).ok_or(DriveError::InvalidArgument)?;
        found(self.files.info(&from))?.ok_or(DriveError::FileNotFound)?;
        // A heal brings the data directory that is already there, damaged.
        self.discard(&to, false)?;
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

    /// The directory of an upload goes with all that is left in it; a staging directory only when nothing is.
    fn drop_staging(&self, staged: &Object<'_>) {
        let directory = staged.directory();
        let multipart = self.system(SystemPlace::Multipart);
        let _ = if directory.starts_with(multipart) {
            self.files.remove_tree(&directory)
        } else {
            self.files.remove_dir(&directory)
        };
    }

    pub(crate) fn commit(
        &self,
        commit: UploadCommit<'_>,
        cancel: &AtomicBool,
    ) -> Result<Option<DataDirectory>, DriveError> {
        let staged = self.object(commit.staged)?;
        let object = self.object(commit.object)?;
        self.refuse_oldest(&object)?;
        let record = self.record_of(&object)?;
        let (previous, mut journal) = self.current(&record)?;
        let before = directories(&journal);
        let data = commit.version.data_dir().filter(|_| commit.inline.is_none());
        self.apply(&mut journal, commit.version, commit.inline)?;
        let staged_record = self.record_of(&staged)?;
        self.stage(&staged_record, &self.encode(&journal)?, true)?;
        if let Some(data) = data {
            self.move_data(&staged, &object, &data)?;
        }
        let replaced = self.keep_previous(&object, dropped(before, &journal), previous)?;
        self.make_parent(&record)?;
        self.publish(&staged_record, &record, cancel)?;
        if self.settings.global_sync {
            self.files.sync_file_systems();
        }
        self.drop_staging(&staged);
        self.count_writes(commit.object.volume, 1);
        Ok(replaced)
    }
}
