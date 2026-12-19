//! Whole files.

use crate::V1Storage;
use anyhow::Result;
use s3lite_stored_model::Location;

impl V1Storage {
    pub(crate) async fn read_whole(&self, volume: String, path: String) -> Result<Vec<u8>> {
        self.on_drive(move |drive| drive.read_all(Location::new(&volume, &path))).await
    }

    pub(crate) async fn write_whole(&self, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        self.on_drive(move |drive| drive.write_all(Location::new(&volume, &path), &bytes)).await
    }
}
