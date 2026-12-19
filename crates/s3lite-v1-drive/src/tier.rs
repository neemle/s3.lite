//! Versions whose data is on a tier: recording that it moved there, and ending the restored copy of it.

use crate::drive::V1Drive;
use crate::errors::from_metadata;
use crate::merge::add_entries;
use s3lite_stored_model::{DataDirId, DataDirectory, DriveError, Entries, Journal, Version, VersionId};

const RESTORE_HEADERS: [&[u8]; 3] = [b"x-amz-restore", b"x-amz-restore-expiry-days", b"x-amz-restore-request-date"];

/// What a change of this kind did to a journal.
pub(crate) enum Tiered {
    /// The journal has no such version.
    Missing,
    Unchanged,
    /// The record changed; these data directories no version reads any more.
    Changed(Vec<DataDirectory>),
}

impl V1Drive {
    /// Puts the changed object version back. Unless another version reads its data too, its inline entry goes and its
    /// data directory is answered.
    fn keep_without_data(
        &self,
        journal: &mut Journal,
        id: VersionId,
        version: Version,
        data: DataDirId,
    ) -> Result<Vec<DataDirectory>, DriveError> {
        let data = DataDirectory::Id(data);
        let mut others = journal.versions.iter().filter(|entry| entry.listed.id != id);
        let shared = others.any(|entry| entry.version.data_dir().as_ref() == Some(&data));
        let format = &self.formats.metadata;
        let entry = format.seal(version, self.settings.writer_stamp).map_err(from_metadata)?;
        let held = journal.inline.clone();
        format.add(journal, entry).map_err(from_metadata)?;
        if shared {
            return Ok(Vec::new());
        }
        self.retain_inline(journal, &[id], false);
        // a version that is left may still read the inline entry through its data directory
        format.keep_readable_inline(journal, &held, Some(id));
        Ok(vec![data])
    }

    /// Takes the restore headers and the local copy off a version moved to a tier; any other stored version is left
    /// as it is.
    pub(crate) fn expire(&self, journal: &mut Journal, id: VersionId) -> Result<Tiered, DriveError> {
        let Some(old) = journal.find(id).map(|entry| entry.version.clone()) else {
            return Ok(Tiered::Missing);
        };
        let Version::Object(mut object) = old else {
            return Ok(Tiered::Unchanged);
        };
        if !self.moved_away(&object) {
            return Ok(Tiered::Unchanged);
        }
        if let Some(user) = object.user.as_mut() {
            user.retain(|(key, _)| !RESTORE_HEADERS.iter().any(|header| key.eq_ignore_ascii_case(header)));
        }
        let data = object.data_dir;
        self.keep_without_data(journal, id, Version::Object(object), data).map(Tiered::Changed)
    }

    /// Records on an object version that its data is on a tier now.
    pub(crate) fn transit(&self, journal: &mut Journal, id: VersionId, system: Entries) -> Result<Tiered, DriveError> {
        if !self.has_system(&system, "transition-status", b"complete") {
            return Err(DriveError::InvalidArgument);
        }
        let Some(old) = journal.find(id).map(|entry| entry.version.clone()) else {
            return Ok(Tiered::Missing);
        };
        let Version::Object(mut object) = old else {
            return Err(DriveError::MethodNotAllowed);
        };
        add_entries(&mut object.system, Some(system), |stored, new| self.same_system_key(stored, new));
        let held = object.system.get_or_insert_default();
        held.retain(|(key, _)| self.internal(key) != Some("inline-data"));
        let data = object.data_dir;
        self.keep_without_data(journal, id, Version::Object(object), data).map(Tiered::Changed)
    }
}
