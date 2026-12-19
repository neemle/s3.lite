use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use s3lite_stored_model::{DriveError, VolumeInfo};
use std::io::ErrorKind;

impl V1Drive {
    pub(crate) fn create_volume(&self, volume: &str) -> Result<(), DriveError> {
        let path = self.volume_path(volume).map_err(|_| DriveError::InvalidArgument)?;
        self.make_parent(&path)?;
        self.files.make_dir(&path).map_err(|error| match error.kind() {
            ErrorKind::AlreadyExists => DriveError::VolumeExists,
            _ => from_io(&error),
        })
    }

    pub(crate) fn create_volumes(&self, volumes: &[&str]) -> Result<(), DriveError> {
        for volume in volumes {
            match self.create_volume(volume) {
                Ok(()) | Err(DriveError::VolumeExists) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub(crate) fn volume_names(&self) -> Result<Vec<String>, DriveError> {
        let entries = self.files.entries(&self.settings.root).map_err(|error| from_io(&error))?;
        let volumes = entries.into_iter().filter(|entry| entry.directory && entry.name.len() >= 3);
        Ok(volumes.map(|entry| entry.name).collect())
    }

    pub(crate) fn examine_volume(&self, volume: &str) -> Result<VolumeInfo, DriveError> {
        let info = found(self.files.info(&self.volume_path(volume)?))?;
        let info = info.filter(|info| info.directory).ok_or(DriveError::VolumeNotFound)?;
        Ok(VolumeInfo {
            name: volume.to_string(),
            created: info.modified,
        })
    }

    pub(crate) fn remove_volume(&self, volume: &str, force: bool) -> Result<(), DriveError> {
        let path = self.volume_path(volume)?;
        self.examine_volume(volume)?;
        if force {
            return self.discard(&path, true);
        }
        self.files.remove_dir(&path).map_err(|error| match error.kind() {
            ErrorKind::DirectoryNotEmpty => DriveError::VolumeNotEmpty,
            _ => from_io(&error),
        })
    }
}
