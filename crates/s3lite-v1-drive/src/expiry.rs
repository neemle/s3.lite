//! Ending the restored copy of a version whose data is on a tier.

use crate::drive::V1Drive;
use crate::errors::from_metadata;
use s3lite_stored_model::{DataDirectory, DriveError, Journal, Version, VersionId};

const RESTORE_HEADERS: [&[u8]; 3] = [b"x-amz-restore", b"x-amz-restore-expiry-days", b"x-amz-restore-request-date"];

impl V1Drive {
    /// Takes the restore headers off a version and answers the local data no other version reads; `None` when the
    /// journal has no such version. Data that was never moved away is the only copy, and is refused.
    pub(crate) fn expire(&self, journal: &mut Journal, id: VersionId) -> Result<Option<Vec<DataDirectory>>, DriveError> {
        let Some(old) = journal.find(id).map(|entry| entry.version.clone()) else {
            return Ok(None);
        };
        let Version::Object(mut object) = old else {
            return Err(DriveError::InvalidArgument);
        };
        if !self.moved_away(&object) {
            return Err(DriveError::InvalidArgument);
        }
        if let Some(user) = object.user.as_mut() {
            user.retain(|(key, _)| !RESTORE_HEADERS.iter().any(|header| key.eq_ignore_ascii_case(header)));
        }
        let data = DataDirectory::Id(object.data_dir);
        let mut others = journal.versions.iter().filter(|entry| entry.listed.id != id);
        let shared = others.any(|entry| entry.version.data_dir().as_ref() == Some(&data));
        let format = &self.formats.metadata;
        let entry = format.seal(Version::Object(object), self.settings.writer_stamp).map_err(from_metadata)?;
        format.add(journal, entry).map_err(from_metadata)?;
        Ok(Some(if shared { Vec::new() } else { vec![data] }))
    }
}
