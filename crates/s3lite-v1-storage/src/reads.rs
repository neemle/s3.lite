//! Reading the bytes of a file: a range into a buffer, or a stream.

use crate::errors::storage_error;
use crate::{V1Storage, pipe};
use anyhow::Result;
use s3lite_ports::ports::storage::StoragePath;
use s3lite_stored_model::{DriveError, Location};
use tokio::io::AsyncRead;

impl V1Storage {
    /// Fills the buffer from the offset on; the count of bytes it holds after. A file with nothing at the offset is an
    /// unexpected end for a buffer that has room.
    pub(crate) async fn read_range(&self, path: StoragePath, offset: i64, buffer: &mut [u8]) -> Result<i64> {
        let offset = u64::try_from(offset).map_err(|_| storage_error(DriveError::InvalidArgument))?;
        let StoragePath { volume, path } = path;
        let room = buffer.len();
        let read = self
            .on_drive(move |drive| {
                let mut bytes = vec![0; room];
                let count = drive.read_at(Location::new(&volume, &path), offset, &mut bytes)?;
                bytes.truncate(count);
                Ok(bytes)
            })
            .await?;
        if read.is_empty() && room > 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        buffer[..read.len()].copy_from_slice(&read);
        Ok(i64::try_from(read.len()).unwrap_or(i64::MAX))
    }

    /// The bytes of a file from an offset, `length` of them or, when that is below 0, all that are left.
    pub(crate) async fn read_stream(
        &self,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        let offset = u64::try_from(offset).map_err(|_| storage_error(DriveError::InvalidArgument))?;
        let length = u64::try_from(length).ok();
        let StoragePath { volume, path } = path;
        let source = self.on_drive(move |drive| drive.read_stream(Location::new(&volume, &path), offset, length)).await?;
        let (tx, rx) = pipe::channel();
        tokio::task::spawn_blocking(move || pipe::pump_out(source, &tx));
        Ok(Box::new(pipe::AsyncChunks::new(rx)))
    }
}
