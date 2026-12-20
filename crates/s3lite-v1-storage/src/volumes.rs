//! Volumes: what the server asks of a drive about its buckets' directories.

use crate::V1Storage;
use anyhow::Result;
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::DriveError;
use s3lite_types::cmd::VolInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;

/// The shortest name a volume has.
const SHORTEST_VOLUME: usize = 3;

/// A volume a request comes from, when it names one, must be there.
pub(crate) fn require_origin(drive: &dyn Drive, origin: &str) -> Result<(), DriveError> {
    if origin.is_empty() {
        return Ok(());
    }
    drive.stat_volume(origin).map(|_| ())
}

impl V1Storage {
    pub(crate) async fn make_volume(&self, volume: String) -> Result<()> {
        if volume.len() < SHORTEST_VOLUME {
            return Err(RequestError::InvalidArgument.into());
        }
        self.on_drive(move |drive| drive.make_volume(&volume)).await
    }

    /// Volumes that exist are no error; the first other failure ends the call.
    pub(crate) async fn make_volumes(&self, volumes: Vec<String>) -> Result<()> {
        for volume in volumes {
            if let Err(error) = self.make_volume(volume).await
                && !s3lite_errkit::has(&error, &StorageError::VolumeExists)
            {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) async fn list_volumes(&self) -> Result<Vec<VolInfo>> {
        let names = self.on_drive(|drive| drive.list_volumes()).await?;
        let listed = names.into_iter().filter(|name| name.len() >= SHORTEST_VOLUME);
        Ok(listed.map(|name| VolInfo { name, ..Default::default() }).collect())
    }

    pub(crate) async fn stat_volume(&self, volume: String) -> Result<VolInfo> {
        let info = self.on_drive(move |drive| drive.stat_volume(&volume)).await?;
        let created = info.created.map(s3lite_time::Timestamp::from).unwrap_or_default();
        Ok(VolInfo { name: info.name, created, ..Default::default() })
    }

    pub(crate) async fn delete_volume(&self, volume: String, force: bool) -> Result<()> {
        self.on_drive(move |drive| drive.delete_volume(&volume, force)).await
    }
}
