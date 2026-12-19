//! Where the volumes and paths of a call lie, and which names are refused.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use s3lite_stored_model::{DriveError, Location, SystemPlace};
use std::path::{Path, PathBuf};

const SHORTEST_VOLUME: usize = 3;
const LONGEST_SEGMENT: usize = 255;

fn climbs(segment: &str) -> bool {
    matches!(segment, "." | "..")
}

fn bad_segment(segment: &str) -> bool {
    segment.is_empty() || climbs(segment) || segment.contains('\0')
}

fn check_volume(volume: &str) -> Result<(), DriveError> {
    if volume.len() < SHORTEST_VOLUME || volume.split('/').any(bad_segment) {
        return Err(DriveError::VolumeNotFound);
    }
    Ok(())
}

/// A path relative to its volume; one trailing `/` marks a directory.
pub(crate) fn check_path(path: &str) -> Result<(), DriveError> {
    let inner = path.strip_suffix('/').unwrap_or(path);
    for segment in inner.split('/') {
        if bad_segment(segment) {
            return Err(DriveError::FileAccessDenied);
        }
        if segment.chars().count() > LONGEST_SEGMENT {
            return Err(DriveError::NameTooLong);
        }
    }
    Ok(())
}

impl V1Drive {
    /// The directory of a volume with a good name, whether it exists or not.
    pub(crate) fn volume_path(&self, volume: &str) -> Result<PathBuf, DriveError> {
        check_volume(volume)?;
        Ok(self.settings.root.join(volume))
    }

    pub(crate) fn below_system(&self, volume: &str) -> bool {
        let system = &self.formats.layout.names().system_directory;
        volume.split('/').next() == Some(system.as_str())
    }

    /// The directory of a volume that exists; volumes below the system directory are not checked.
    pub(crate) fn volume(&self, volume: &str) -> Result<PathBuf, DriveError> {
        let path = self.volume_path(volume)?;
        self.refuse_links(&self.settings.root, volume)?;
        if self.below_system(volume) || found(self.files.info(&path))?.is_some_and(|info| info.directory) {
            return Ok(path);
        }
        Err(DriveError::VolumeNotFound)
    }

    /// A link in a path could lead out of the drive, so none is followed: each directory of the path that is there is
    /// looked at, and the first that is a link refuses the path. System volumes are the drive's own and are not looked at.
    pub(crate) fn refuse_links(&self, base: &Path, path: &str) -> Result<(), DriveError> {
        if self.below_system(path) && base == self.settings.root {
            return Ok(());
        }
        let mut walked = base.to_path_buf();
        for segment in path.strip_suffix('/').unwrap_or(path).split('/') {
            walked.push(segment);
            if self.files.is_link(&walked).map_err(|error| from_io(&error))? {
                return Err(DriveError::FileAccessDenied);
            }
        }
        Ok(())
    }

    /// The path of this server for a location in a volume that exists.
    pub(crate) fn locate(&self, at: Location<'_>) -> Result<PathBuf, DriveError> {
        let volume = self.volume(at.volume)?;
        check_path(at.path)?;
        self.refuse_links(&volume, at.path)?;
        Ok(volume.join(at.path))
    }

    /// Whether writes to a volume are counted.
    pub(crate) fn counted(&self, volume: &str) -> bool {
        !self.below_system(volume)
    }

    /// Whether a first record written in place is flushed: only that of a multipart upload is.
    pub(crate) fn flushes_first_record(&self, at: Location<'_>) -> bool {
        let multipart = self.system(SystemPlace::Multipart);
        self.settings.root.join(at.volume).join(at.path).starts_with(multipart)
    }
}
