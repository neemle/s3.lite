//! Making files and moving the parts of an upload.

use crate::errors::storage_error;
use crate::{V1Storage, pipe, volumes};
use anyhow::Result;
use s3lite_ports::ports::storage::{FileSource, StoragePath};
use s3lite_stored_model::{DriveError, Location};

impl V1Storage {
    /// A new file with the bytes of the source; a volume the request comes from must be there.
    pub(crate) async fn create_from(&self, origin: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        let FileSource { size, reader } = source;
        let size = u64::try_from(size).ok();
        let StoragePath { volume, path } = path;
        let (tx, rx) = pipe::channel();
        let made = self.on_drive(move |drive| {
            volumes::require_origin(drive, &origin)?;
            drive.create_file(Location::new(&volume, &path), size, &mut pipe::SyncChunks::new(rx))
        });
        let (made, ()) = tokio::join!(made, pipe::pump_in(reader, tx));
        made
    }

    /// Moves the file of a part into its upload and writes the record of the part beside it.
    pub(crate) async fn move_part(&self, from: (String, String), to: (String, String), record: Vec<u8>) -> Result<()> {
        // a part is a file: a directory on either side is refused before the drive is asked
        if from.1.ends_with('/') || to.1.ends_with('/') {
            return Err(storage_error(DriveError::FileAccessDenied));
        }
        self.on_drive(move |drive| {
            drive.rename_part(Location::new(&from.0, &from.1), Location::new(&to.0, &to.1), &record)
        })
        .await
    }
}
