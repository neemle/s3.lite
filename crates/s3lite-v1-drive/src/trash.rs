//! Removal: whatever goes is first moved to the trash, then purged.

use crate::drive::V1Drive;
use crate::errors::{found, from_io, unless_missing};
use s3lite_stored_model::{DriveError, Location, Removing, SystemPlace};
use std::io::ErrorKind;
use std::path::Path;
use uuid::Uuid;

impl V1Drive {
    /// Moves a file or a tree to the trash; what is not there is already gone.
    pub(crate) fn discard(&self, path: &Path, immediate: bool) -> Result<(), DriveError> {
        let entry = self.system(SystemPlace::TrashEntry(Uuid::new_v4().into_bytes()));
        match self.files.rename(path, &entry) {
            Ok(()) if immediate => self.destroy(&entry),
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) if error.kind() == ErrorKind::StorageFull => self.destroy(path),
            Err(error) => Err(from_io(&error)),
        }
    }

    /// Removes a file or a tree for good.
    pub(crate) fn destroy(&self, path: &Path) -> Result<(), DriveError> {
        let Some(info) = found(self.files.info(path))? else {
            return Ok(());
        };
        if info.directory {
            return unless_missing(self.files.remove_tree(path));
        }
        unless_missing(self.files.remove_file(path))
    }

    pub(crate) fn empty_trash(&self) -> Result<(), DriveError> {
        let trash = self.system(SystemPlace::Trash);
        for entry in found(self.files.entries(&trash))?.unwrap_or_default() {
            self.destroy(&trash.join(entry.name))?;
        }
        Ok(())
    }

    /// Removes a directory and those above it while they are empty, up to but never including `top`.
    pub(crate) fn prune(&self, directory: &Path, top: &Path) {
        let mut current = directory;
        while current != top && current.starts_with(top) {
            if self.files.remove_dir(current).is_err() {
                break;
            }
            current = current.parent().unwrap_or(top);
        }
    }

    pub(crate) fn prune_above(&self, path: &Path, top: &Path) {
        self.prune(path.parent().unwrap_or(top), top);
    }

    pub(crate) fn in_staging(&self, path: &Path) -> bool {
        let trash = self.system(SystemPlace::Trash);
        path.starts_with(trash.parent().unwrap_or(&trash))
    }

    /// Removes the directory of a staged file that was not written in full.
    pub(crate) fn drop_parent(&self, path: &Path) {
        let _ = self.files.remove_tree(path.parent().unwrap_or(path));
    }

    pub(crate) fn delete_at(&self, at: Location<'_>, how: Removing) -> Result<(), DriveError> {
        let path = self.locate(at)?;
        if how.recursive {
            self.discard(&path, how.immediate)?;
        } else if !self.remove_single(&path, at.path.ends_with('/'))? {
            return Ok(());
        }
        self.prune_above(&path, &self.settings.root.join(at.volume));
        Ok(())
    }

    /// Removes a file or an empty directory; `false` when a directory that is not empty stays.
    fn remove_single(&self, path: &Path, as_directory: bool) -> Result<bool, DriveError> {
        let Some(info) = found(self.files.info(path))? else {
            return Ok(true);
        };
        let removed = if info.directory {
            self.files.remove_dir(path)
        } else {
            self.files.remove_file(path)
        };
        match removed {
            Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty && as_directory => Err(DriveError::FileNotFound),
            Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => Ok(false),
            other => unless_missing(other).map(|()| true),
        }
    }

    pub(crate) fn delete_many(&self, volume: &str, paths: &[&str]) -> Result<(), DriveError> {
        for path in paths {
            self.discard(&self.locate(Location::new(volume, path))?, false)?;
        }
        Ok(())
    }
}
