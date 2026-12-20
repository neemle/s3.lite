//! The `StorageAPI` of a local drive over the rewritten drive crate (`s3lite-v1-drive`). The calls this crate ports are
//! answered from the drive, in the errors and results the server has always had from its drives; the calls it does not
//! port yet are handed to the storage it stands in front of.

mod entries;
mod errors;
mod forward;
mod parts;
mod pipe;
mod plain;
mod reads;
mod volumes;
mod writes;

#[cfg(test)]
mod tests;

use s3lite_ports::ports::drive::Drive;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_stored_model::DriveError;
use std::sync::Arc;

/// A drive of the rewritten format, with the storage that answers what it does not.
pub struct V1Storage {
    drive: Arc<dyn Drive>,
    rest: Arc<dyn StorageAPI>,
}

impl V1Storage {
    pub fn new(drive: Arc<dyn Drive>, rest: Arc<dyn StorageAPI>) -> Self {
        Self { drive, rest }
    }

    /// Runs a blocking call of the drive off the async threads.
    pub(crate) async fn on_drive<T: Send + 'static>(
        &self,
        call: impl FnOnce(&dyn Drive) -> Result<T, DriveError> + Send + 'static,
    ) -> anyhow::Result<T> {
        let drive = self.drive.clone();
        match tokio::task::spawn_blocking(move || call(&*drive)).await {
            Ok(answer) => answer.map_err(errors::storage_error),
            Err(_) => Err(anyhow::anyhow!("a call of the drive ended abnormally")),
        }
    }
}
