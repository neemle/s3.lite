//! Committing a staged upload into an object, in the order of node 1C section 1: the merged record is staged, the data
//! directory is renamed in, the previous record is kept beside the replaced data, and the rename of the record is the
//! commit point.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::records::{Object, directories, dropped};
use s3lite_stored_model::{DataDirectory, DriveError, ObjectFile, UploadCommit};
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
        self.make_parent(&to)?;
        self.files.rename(&from, &to).map_err(|error| from_io(&error))
    }

    /// The replaced data directory that is on this drive, with the previous record copied into it.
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
            if found(self.files.info(&directory))?.is_none() {
                continue;
            }
            if let (DataDirectory::Id(id), Some(previous)) = (&data, &previous) {
                let backup = self.file_of(&object.volume, object.at.path, ObjectFile::RecordBackup(*id))?;
                self.stage(&backup, previous, true)?;
            }
            return Ok(Some(data));
        }
        Ok(None)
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
        let _ = self.files.remove_tree(&staged.directory());
        self.count_writes(commit.object.volume, 1);
        Ok(replaced)
    }
}
