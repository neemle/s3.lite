//! The version record of an object: where it lies, how it is loaded and how it is changed.

use crate::drive::V1Drive;
use crate::errors::{found, from_layout, from_metadata};
use s3lite_stored_model::{
    DataDirId, DataDirectory, DriveError, InlineData, Journal, Location, MetadataError, ObjectFile, PartHome, Version,
    VersionEntry, VersionId,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// A call abandoned at its deadline does not rename what it staged.
pub(crate) fn alive(cancel: &AtomicBool) -> Result<(), DriveError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(DriveError::Canceled);
    }
    Ok(())
}

/// The data directories the versions of a journal refer to.
pub(crate) fn directories(journal: &Journal) -> Vec<DataDirectory> {
    journal.versions.iter().filter_map(|entry| entry.version.data_dir()).collect()
}

/// Those of `before` that no version of the journal refers to any more.
pub(crate) fn dropped(before: Vec<DataDirectory>, journal: &Journal) -> Vec<DataDirectory> {
    let after = directories(journal);
    before.into_iter().filter(|directory| !after.contains(directory)).collect()
}

/// What a call answers for an object without a record.
pub(crate) fn absent(id: VersionId) -> DriveError {
    if id.0 == [0; 16] {
        return DriveError::FileNotFound;
    }
    DriveError::VersionNotFound
}

/// Whether a record is text of the oldest form.
pub(crate) fn oldest_form(record: &[u8]) -> bool {
    record.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{')
}

/// How the record of an object is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Current,
    /// Text of the oldest form where a record belongs.
    Text,
    /// The file of the oldest form, beside no record: only a drive laid out as the first servers laid theirs has one.
    File,
}

/// The record of an object as it lies, and what it holds.
pub(crate) struct Held {
    pub journal: Journal,
    pub form: Form,
}

/// An object directory of a volume that exists.
pub(crate) struct Object<'name> {
    pub at: Location<'name>,
    pub volume: PathBuf,
}

impl Object<'_> {
    pub(crate) fn directory(&self) -> PathBuf {
        self.volume.join(self.at.path)
    }
}

impl V1Drive {
    pub(crate) fn object<'name>(&self, at: Location<'name>) -> Result<Object<'name>, DriveError> {
        self.locate(at)?;
        let volume = self.settings.root.join(at.volume);
        Ok(Object { at, volume })
    }

    /// A file of the object or staging directory `path` of a volume.
    pub(crate) fn file_of(&self, volume: &Path, path: &str, file: ObjectFile) -> Result<PathBuf, DriveError> {
        let relative = self.formats.layout.file_path(path, file).map_err(from_layout)?;
        Ok(volume.join(relative))
    }

    pub(crate) fn record_of(&self, object: &Object<'_>) -> Result<PathBuf, DriveError> {
        self.file_of(&object.volume, object.at.path, ObjectFile::Record)
    }

    /// The bytes of a record; an empty file is no record.
    pub(crate) fn load(&self, record: &Path) -> Result<Option<Vec<u8>>, DriveError> {
        let bytes = found(self.files.read(record))?;
        Ok(bytes.filter(|bytes| !bytes.is_empty()))
    }

    pub(crate) fn decode(&self, bytes: &[u8]) -> Result<Journal, DriveError> {
        self.formats.metadata.decode(bytes).map_err(from_metadata)
    }

    pub(crate) fn encode(&self, journal: &Journal) -> Result<Vec<u8>, DriveError> {
        self.formats.metadata.encode(journal).map_err(from_metadata)
    }

    /// The bytes of the record of an object, and their form, as they lie; a record of the oldest form is looked for
    /// only on a drive that can hold one.
    pub(crate) fn raw(&self, volume: &Path, path: &str) -> Result<Option<(Vec<u8>, Form)>, DriveError> {
        if let Some(bytes) = self.load(&self.file_of(volume, path, ObjectFile::Record)?)? {
            let form = if oldest_form(&bytes) { Form::Text } else { Form::Current };
            return Ok(Some((bytes, form)));
        }
        if !self.first_layout()? {
            return Ok(None);
        }
        let oldest = self.file_of(volume, path, ObjectFile::OldestRecord)?;
        Ok(self.load(&oldest)?.map(|bytes| (bytes, Form::File)))
    }

    /// The journal of a record of the oldest form; text that does not parse is a damaged record.
    pub(crate) fn convert(&self, text: &[u8], converted: bool) -> Result<Journal, DriveError> {
        self.formats.oldest.convert(text, converted).map_err(from_metadata)
    }

    /// The journal of the bytes of a record of the form given; `converted` is for a record that a write keeps.
    pub(crate) fn read_form(&self, bytes: &[u8], form: Form, converted: bool) -> Result<Journal, DriveError> {
        match form {
            Form::Current => self.decode(bytes),
            Form::Text | Form::File => self.convert(bytes, converted),
        }
    }

    /// The record of an object whichever form it lies in; `None` when there is none.
    pub(crate) fn held(&self, object: &Object<'_>) -> Result<Option<Held>, DriveError> {
        let Some((bytes, form)) = self.raw(&object.volume, object.at.path)? else {
            return Ok(None);
        };
        Ok(Some(Held {
            journal: self.read_form(&bytes, form, false)?,
            form,
        }))
    }

    /// The record a new version joins: one that cannot be read is replaced by a new one.
    pub(crate) fn current(&self, record: &Path) -> Result<(Option<Vec<u8>>, Journal), DriveError> {
        let Some(bytes) = self.load(record)? else {
            return Ok((None, Journal::default()));
        };
        let journal = match self.formats.metadata.decode(&bytes) {
            Ok(journal) => journal,
            Err(MetadataError::Corrupt(_) | MetadataError::Unrecognized) => Journal::default(),
            Err(error) => return Err(from_metadata(error)),
        };
        Ok((Some(bytes), journal))
    }

    /// Keeps the remote object of a version that is replaced or removed.
    pub(crate) fn remember(&self, journal: &mut Journal, old: &Version, free: VersionId) -> Result<(), DriveError> {
        let format = &self.formats.metadata;
        let marker = format.remember_remote(old, free, self.settings.writer_stamp);
        let Some(marker) = marker.map_err(from_metadata)? else {
            return Ok(());
        };
        format.add(journal, marker).map_err(from_metadata)
    }

    /// Keeps the remote object of the version of this identity, when there is one and a free version is asked for.
    pub(crate) fn keep_remote(
        &self,
        journal: &mut Journal,
        id: VersionId,
        free: Option<VersionId>,
    ) -> Result<(), DriveError> {
        let old = journal.find(id).map(|entry| entry.version.clone());
        match old.zip(free) {
            Some((old, free)) => self.remember(journal, &old, free),
            None => Ok(()),
        }
    }

    /// Adds an entry, or replaces the one of its identity; the inline data a version that is left still reads is kept.
    pub(crate) fn put_entry(&self, journal: &mut Journal, entry: VersionEntry) -> Result<(), DriveError> {
        let format = &self.formats.metadata;
        let (held, id) = (journal.inline.clone(), entry.listed.id);
        format.add(journal, entry).map_err(from_metadata)?;
        // the version that is replaced does not read what it had: its inline data goes, whatever the new one is
        format.keep_readable_inline(journal, &held, Some(id));
        Ok(())
    }

    /// Adds a version, or replaces the one of its identity, with its inline shard.
    pub(crate) fn apply(
        &self,
        journal: &mut Journal,
        version: Version,
        inline: Option<Vec<u8>>,
    ) -> Result<(), DriveError> {
        let format = &self.formats.metadata;
        let id = version.id();
        let entry = format.seal(version, self.settings.writer_stamp).map_err(from_metadata)?;
        let replaced = journal.find(id).is_some();
        if replaced {
            format.protect_readers(journal, id, inline.as_deref()).map_err(from_metadata)?;
        }
        let held = journal.inline.clone();
        self.put_entry(journal, entry)?;
        match inline {
            Some(shard) => format.set_inline_shard(journal, id, shard),
            // the data of what replaces a version is not in the record: what the old one held there is stale, unless
            // another version reads it
            None if replaced => {
                self.retain_inline(journal, &[id], false);
                format.keep_readable_inline(journal, &held, Some(id));
            }
            None => {}
        }
        Ok(())
    }

    /// Keeps, or with `keep` false removes, the inline entries that are under a name of one of these versions;
    /// `true` when any entry went.
    pub(crate) fn retain_inline(&self, journal: &mut Journal, ids: &[VersionId], keep: bool) -> bool {
        let mut probe = Journal {
            versions: journal.versions.clone(),
            ..Journal::default()
        };
        let held = journal.inline.len();
        journal.inline.retain(|item| {
            // The codec knows the names; asked with one entry of this name, it tells whether a version reads it.
            probe.inline = vec![InlineData {
                key: item.key.clone(),
                shard: vec![0],
            }];
            let format = &self.formats.metadata;
            ids.iter().any(|id| format.inline_shard(&probe, *id).is_some()) == keep
        });
        journal.inline.len() < held
    }

    /// The directory of a data directory; `None` for a name that is not one plain segment.
    pub(crate) fn data_directory(
        &self,
        volume: &Path,
        path: &str,
        data: &DataDirectory,
    ) -> Result<Option<PathBuf>, DriveError> {
        match data {
            DataDirectory::Id(data) => {
                let first = self.file_of(volume, path, ObjectFile::Part(PartHome::DataDirectory(*data), 1))?;
                Ok(first.parent().map(Path::to_path_buf))
            }
            DataDirectory::Named(name) => {
                let name = std::str::from_utf8(name).ok().filter(|name| !name.contains(['/', '.', '\0']));
                Ok(name.filter(|name| !name.is_empty()).map(|name| volume.join(path).join(name)))
            }
        }
    }

    /// Where the record of an object is kept when a data directory is replaced: in the directory itself, whether it is
    /// named by an identity or is the converted one; `None` for a name that is not one plain segment.
    pub(crate) fn backup_of(&self, object: &Object<'_>, data: &DataDirectory) -> Result<Option<PathBuf>, DriveError> {
        if let DataDirectory::Id(id) = data {
            return self.file_of(&object.volume, object.at.path, ObjectFile::RecordBackup(*id)).map(Some);
        }
        // only a name can fail to be a directory here: an identity has been answered above
        let Some(directory) = self.data_directory(&object.volume, object.at.path, data).ok().flatten() else {
            return Ok(None);
        };
        // the layout names the backup of an identity: the last segment is the name of every backup
        let sample = self.file_of(&object.volume, object.at.path, ObjectFile::RecordBackup(DataDirId([0; 16])))?;
        Ok(Path::new(&sample).file_name().map(|name| directory.join(name)))
    }

    /// Moves data no version needs to the trash. The record no longer names it, so what cannot be moved is left.
    pub(crate) fn discard_data(&self, object: &Object<'_>, unused: &[DataDirectory]) {
        for data in unused {
            if let Ok(Some(directory)) = self.data_directory(&object.volume, object.at.path, data) {
                let _ = self.discard(&directory, false);
            }
        }
    }
}
