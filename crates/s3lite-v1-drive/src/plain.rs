//! Whole files, streams and appends.

use crate::drive::V1Drive;
use crate::errors::{found, from_io};
use crate::files::Mode;
use s3lite_stored_model::{DriveError, Location};
use std::io::{self, Read};
use std::path::Path;

fn read_fully(source: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read(&mut buffer[filled..])? {
            0 => break,
            count => filled += count,
        }
    }
    Ok(filled)
}

impl V1Drive {
    pub(crate) fn list(&self, at: Location<'_>, count: usize) -> Result<Vec<String>, DriveError> {
        let volume = self.volume(at.volume)?;
        let directory = if at.path.is_empty() { volume } else { self.locate(at)? };
        let entries = found(self.files.entries(&directory))?.ok_or(DriveError::FileNotFound)?;
        let names = entries.into_iter().map(|entry| {
            if entry.directory {
                format!("{}/", entry.name)
            } else {
                entry.name
            }
        });
        Ok(names.take(if count == 0 { usize::MAX } else { count }).collect())
    }

    pub(crate) fn whole(&self, at: Location<'_>) -> Result<Vec<u8>, DriveError> {
        self.files.read(&self.locate(at)?).map_err(|error| from_io(&error))
    }

    /// Writes a file in place.
    pub(crate) fn put(&self, path: &Path, source: &mut dyn Read, mode: Mode) -> Result<u64, DriveError> {
        self.make_parent(path)?;
        self.files.write(path, source, mode).map_err(|error| from_io(&error))
    }

    pub(crate) fn flush(&self, path: &Path) -> Result<(), DriveError> {
        self.files.sync(path).map_err(|error| from_io(&error))
    }

    fn put_flushed(&self, path: &Path, mut bytes: &[u8], mode: Mode) -> Result<(), DriveError> {
        self.put(path, &mut bytes, mode)?;
        self.flush(path)
    }

    pub(crate) fn create(&self, at: Location<'_>, size: Option<u64>, source: &mut dyn Read) -> Result<(), DriveError> {
        let path = self.locate(at)?;
        let result = self.fill(&path, size, source).and_then(|()| self.flush(&path));
        if result.is_err() && self.in_staging(&path) {
            self.drop_parent(&path);
        }
        result
    }

    fn fill(&self, path: &Path, size: Option<u64>, source: &mut dyn Read) -> Result<(), DriveError> {
        let Some(size) = size else {
            return self.put(path, source, Mode::New).map(|_| ());
        };
        let written = self.put(path, &mut Read::take(&mut *source, size), Mode::New)?;
        if written < size {
            return Err(DriveError::LessData);
        }
        let mut beyond = [0];
        match source.read(&mut beyond).map_err(|error| from_io(&error))? {
            0 => Ok(()),
            _ => Err(DriveError::MoreData),
        }
    }

    pub(crate) fn append(&self, at: Location<'_>, bytes: &[u8]) -> Result<(), DriveError> {
        self.put_flushed(&self.locate(at)?, bytes, Mode::Append)
    }

    pub(crate) fn overwrite(&self, at: Location<'_>, bytes: &[u8]) -> Result<(), DriveError> {
        self.put_flushed(&self.locate(at)?, bytes, Mode::Replace)
    }

    /// The length of a regular file; anything else is refused.
    fn file_length(&self, path: &Path) -> Result<u64, DriveError> {
        let info = self.files.info(path).map_err(|error| from_io(&error))?;
        if info.file {
            return Ok(info.length);
        }
        Err(DriveError::FileNotFound)
    }

    pub(crate) fn positional(&self, at: Location<'_>, offset: u64, buffer: &mut [u8]) -> Result<usize, DriveError> {
        let path = self.locate(at)?;
        self.file_length(&path)?;
        let mut file = self.files.open(&path, offset).map_err(|error| from_io(&error))?;
        read_fully(&mut *file, buffer).map_err(|error| from_io(&error))
    }

    pub(crate) fn stream(
        &self,
        at: Location<'_>,
        offset: u64,
        length: Option<u64>,
    ) -> Result<Box<dyn Read + Send>, DriveError> {
        let path = self.locate(at)?;
        let size = self.file_length(&path)?;
        let wanted = length.unwrap_or_else(|| size.saturating_sub(offset));
        if offset.checked_add(wanted).is_none_or(|end| end > size) {
            return Err(DriveError::FileCorrupt);
        }
        let file = self.files.open(&path, offset).map_err(|error| from_io(&error))?;
        Ok(Box::new(file.take(wanted)))
    }
}
