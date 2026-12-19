use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::files::Mode;
use s3lite_stored_model::{DriveError, Location};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

pub(crate) const PART_RECORD_SUFFIX: &str = ".meta";

fn part_record(part: PathBuf) -> PathBuf {
    let mut name = part.into_os_string();
    name.push(PART_RECORD_SUFFIX);
    PathBuf::from(name)
}

/// A destination that is taken by a directory, or lies below a file, is refused as access denied.
fn occupied(error: &io::Error) -> DriveError {
    match error.kind() {
        ErrorKind::NotADirectory
        | ErrorKind::AlreadyExists
        | ErrorKind::IsADirectory
        | ErrorKind::DirectoryNotEmpty => DriveError::FileAccessDenied,
        _ => from_io(error),
    }
}

impl V1Drive {
    pub(crate) fn move_file(&self, from: Location<'_>, to: Location<'_>) -> Result<(), DriveError> {
        let (source, target) = (self.locate(from)?, self.locate(to)?);
        if from.path.ends_with('/') != to.path.ends_with('/') {
            return Err(DriveError::FileAccessDenied);
        }
        if to.path.ends_with('/') {
            self.clear_destination(&target)?;
        }
        self.move_into(&source, &target)?;
        self.prune_above(&source, &self.settings.root.join(from.volume));
        Ok(())
    }

    fn move_into(&self, source: &Path, target: &Path) -> Result<(), DriveError> {
        self.make_parent(target)?;
        self.files.rename(source, target).map_err(|error| from_io(&error))
    }

    /// A directory can only take the place of an absent or empty one.
    fn clear_destination(&self, target: &Path) -> Result<(), DriveError> {
        let entries = found(self.files.entries(target))?;
        if entries.is_some_and(|entries| !entries.is_empty()) {
            return Err(DriveError::FileAccessDenied);
        }
        Ok(())
    }

    /// Puts a record back as it was, or takes it away when there was none; a failure leaves what is there.
    fn put_back(&self, record: &Path, old: Option<Vec<u8>>) {
        match old {
            Some(bytes) => {
                let _ = self.put(record, &mut bytes.as_slice(), Mode::Replace);
            }
            None => {
                let _ = self.files.remove_file(record);
            }
        }
    }

    pub(crate) fn move_part(&self, from: Location<'_>, to: Location<'_>, mut record: &[u8]) -> Result<(), DriveError> {
        let (source, target) = (self.locate(from)?, self.locate(to)?);
        match found(self.files.info(&source)) {
            Ok(Some(_)) => {}
            Ok(None) | Err(DriveError::FileAccessDenied) => return Err(DriveError::UploadNotFound),
            Err(error) => return Err(error),
        }
        let parent = target.parent().unwrap_or(&target);
        self.files.make_dirs(parent).map_err(|error| occupied(&error))?;
        // the record of the new part is there before the part is: the one that is replaced is read with the record
        // beside it, so the two are never of different parts
        let record_path = part_record(target.clone());
        let old = found(self.files.read(&record_path))?;
        self.put(&record_path, &mut record, Mode::Replace)?;
        if let Err(error) = self.flush(&record_path) {
            self.put_back(&record_path, old);
            return Err(error);
        }
        let moved = self.files.rename(&source, &target).map_err(|error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::PermissionDenied => DriveError::UploadNotFound,
            _ => occupied(&error),
        });
        if let Err(error) = moved {
            self.put_back(&record_path, old);
            return Err(error);
        }
        self.prune_above(&source, &self.settings.root.join(from.volume));
        Ok(())
    }
}
