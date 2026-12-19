//! Opening a drive and telling which drive it is.

use crate::drive::{V1Drive, locked};
use crate::errors::{found, from_io, from_layout, unless_missing};
use s3lite_stored_model::{DriveError, DriveFormat, DriveId, Distribution, StoredEntry, SystemPlace};
use std::io::{self, ErrorKind};
use std::path::Path;
use uuid::Uuid;

const LISTING_CACHE: &str = ".metacache";
const SYSTEM_SUFFIX: &str = ".sys";

fn open_error(error: &io::Error) -> DriveError {
    match error.kind() {
        ErrorKind::PermissionDenied => DriveError::DriveAccessDenied,
        ErrorKind::NotADirectory | ErrorKind::AlreadyExists => DriveError::NotADirectory,
        _ => from_io(error),
    }
}

/// A system directory of the form every product gives it.
fn is_system_directory(name: &str) -> bool {
    name.len() > SYSTEM_SUFFIX.len() && name.starts_with('.') && name.ends_with(SYSTEM_SUFFIX)
}

impl V1Drive {
    pub(crate) fn prepare(&mut self) -> Result<(), DriveError> {
        self.settings.root = std::path::absolute(&self.settings.root).map_err(|error| from_io(&error))?;
        self.make_root()?;
        self.refuse_foreign()?;
        self.clear_temporary()?;
        self.clear_probes()?;
        self.clear_listing_caches()?;
        let format = self.load_format()?;
        self.make_system_directories()?;
        format.map_or(Ok(()), |format| self.check_position(&format))
    }

    fn make_root(&self) -> Result<(), DriveError> {
        let root = &self.settings.root;
        self.files.make_dirs(root).map_err(|error| open_error(&error))
    }

    fn refuse_foreign(&self) -> Result<(), DriveError> {
        let own = &self.formats.layout.names().system_directory;
        let entries = self.files.entries(&self.settings.root).map_err(|error| open_error(&error))?;
        let foreign = entries
            .iter()
            .any(|entry| entry.directory && is_system_directory(&entry.name) && entry.name != *own);
        if foreign {
            return Err(DriveError::ForeignSystemDirectory);
        }
        Ok(())
    }

    /// Moves the staging directory of the last run aside and removes what was moved.
    fn clear_temporary(&self) -> Result<(), DriveError> {
        let trash = self.system(SystemPlace::Trash);
        let staging = trash.parent().unwrap_or(&trash);
        if found(self.files.info(staging))?.is_some() {
            let aside = self.system(SystemPlace::OldStaging(Uuid::new_v4().into_bytes()));
            self.make_parent(&aside)?;
            self.files.rename(staging, &aside).map_err(|error| from_io(&error))?;
        }
        unless_missing(self.files.remove_tree(&self.system(SystemPlace::OldStagingRoot)))
    }

    fn clear_probes(&self) -> Result<(), DriveError> {
        let root = &self.settings.root;
        for entry in self.files.entries(root).map_err(|error| from_io(&error))? {
            if self.formats.layout.entry(&entry.name) == StoredEntry::ProbeFile {
                unless_missing(self.files.remove_file(&root.join(&entry.name)))?;
            }
        }
        Ok(())
    }

    fn clear_listing_caches(&self) -> Result<(), DriveError> {
        let buckets = self.system(SystemPlace::Buckets);
        for entry in found(self.files.entries(&buckets))?.unwrap_or_default() {
            unless_missing(self.files.remove_tree(&buckets.join(&entry.name).join(LISTING_CACHE)))?;
        }
        Ok(())
    }

    fn make_system_directories(&self) -> Result<(), DriveError> {
        for place in SystemPlace::NEW_DRIVE {
            self.files.make_dirs(&self.system(place)).map_err(|error| from_io(&error))?;
        }
        Ok(())
    }

    pub(crate) fn make_parent(&self, path: &Path) -> Result<(), DriveError> {
        let parent = path.parent().unwrap_or(path);
        self.files.make_dirs(parent).map_err(|error| from_io(&error))
    }

    /// The format record; `None` on an unformatted drive.
    fn load_format(&self) -> Result<Option<DriveFormat>, DriveError> {
        let path = self.system(SystemPlace::FormatRecord);
        match self.files.read(&path) {
            Ok(bytes) => self.formats.layout.decode_format(&bytes).map(Some).map_err(from_layout),
            Err(error) => self.format_error(&error).map(|()| None),
        }
    }

    /// Success when the record is just not there on a drive that is.
    fn format_error(&self, error: &io::Error) -> Result<(), DriveError> {
        match error.kind() {
            ErrorKind::NotFound => found(self.files.info(&self.settings.root))?
                .map(|_| ())
                .ok_or(DriveError::DriveNotFound),
            ErrorKind::PermissionDenied => Err(DriveError::DriveAccessDenied),
            _ => Err(DriveError::CorruptedBackend),
        }
    }

    fn check_position(&self, format: &DriveFormat) -> Result<(), DriveError> {
        let position = self.formats.layout.position(format).map_err(from_layout)?;
        match self.settings.position {
            Some(configured) if configured != position => Err(DriveError::InconsistentDrive),
            _ => Ok(()),
        }
    }

    /// The identity of the drive; an unchanged format record is not read again.
    pub(crate) fn current_id(&self) -> Result<DriveId, DriveError> {
        let path = self.system(SystemPlace::FormatRecord);
        let seen = match self.files.info(&path) {
            Ok(info) => (info.modified, info.length),
            Err(error) => return Err(self.format_error(&error).err().unwrap_or(DriveError::Unformatted)),
        };
        let mut known = locked(&self.known_id);
        if let Some((before, id)) = known.as_ref()
            && *before == seen
        {
            return Ok(id.clone());
        }
        let format = self.load_format()?.ok_or(DriveError::Unformatted)?;
        self.check_position(&format)?;
        *known = Some((seen, format.this.clone()));
        Ok(format.this)
    }

    /// Whether the format record names the distribution of the first servers, the only drives that can still hold an
    /// object of the oldest form. A drive without a format record is no drive to answer for it: that is an error, not
    /// a "no".
    pub(crate) fn first_layout(&self) -> Result<bool, DriveError> {
        let path = self.system(SystemPlace::FormatRecord);
        let info = self.files.info(&path).map_err(|error| self.format_error(&error).err().unwrap_or(DriveError::Unformatted))?;
        let seen = (info.modified, info.length);
        let mut known = locked(&self.known_layout);
        if let Some((before, first)) = known.as_ref()
            && *before == seen
        {
            return Ok(*first);
        }
        let format = self.load_format()?.ok_or(DriveError::Unformatted)?;
        let first = Distribution::named(&format.distribution) == Some(Distribution::Crc32);
        *known = Some((seen, first));
        Ok(first)
    }

    /// Unformatted, or healing has left its progress file.
    pub(crate) fn needs_healing(&self) -> Result<bool, DriveError> {
        if found(self.files.info(&self.system(SystemPlace::FormatRecord)))?.is_none() {
            return Ok(true);
        }
        found(self.files.info(&self.system(SystemPlace::HealProgress))).map(|info| info.is_some())
    }
}
