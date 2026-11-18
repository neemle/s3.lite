//! PORT OF go-src/cmd/bitrot-whole.go (91 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// Implementation to calculate bitrot for the whole file.
pub struct WholeBitrotWriter {
    pub disk: Arc<dyn StorageAPI>,
    pub volume: String,
    pub file_path: String,
    pub shard_size: i64, // This is the shard size of the erasure logic
    pub hash: BitrotHash, // For bitrot hash (embedded hash.Hash)
}

impl WholeBitrotWriter {
    pub async fn write_from(&mut self, bytes: &[u8]) -> Result<usize> {
        self.disk.append_file(&Ctx::background(), self.volume.to_string(), self.file_path.to_string(), bytes.to_vec()).await?;
        self.hash.write_from(bytes)?;
        Ok(bytes.len())
    }

    pub async fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

// Returns whole-file bitrot writer.
pub(crate) fn new_whole_bitrot_writer(disk: Arc<dyn StorageAPI>, volume: &str, file_path: &str, algo: BitrotAlgorithm, shard_size: i64) -> WholeBitrotWriter {
    WholeBitrotWriter { disk: disk, volume: volume.to_string(), file_path: file_path.to_string(), shard_size: shard_size, hash: algo.new() }
}

// Implementation to verify bitrot for the whole file.
pub(crate) struct WholeBitrotReader {
    pub disk: Arc<dyn StorageAPI>,
    pub volume: String,
    pub file_path: String,
    pub verifier: Option<BitrotVerifier>, // Holds the bit-rot info
    pub till_offset: i64, // Affects the length of data requested in disk.ReadFile depending on Read()'s offset
    pub buf: Option<Vec<u8>>, // Holds bit-rot verified data
}

impl WholeBitrotReader {
    pub async fn read_at_offset(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        if self.buf.is_none() {
            let mut data = vec![0u8; (self.till_offset - offset) as usize];
            self.disk.read_file(&Ctx::background(), StoragePath::new(self.volume.to_string(), self.file_path.to_string()), FileSlice { offset, buf: &mut data }, self.verifier.as_mut()).await?;
            self.buf = Some(data);
        }
        let held = self.buf.as_mut().unwrap();
        if held.len() < buffer.len() {
            return Err(StorageError::LessData.into());
        }
        let n = std::cmp::min(buffer.len(), held.len());
        buffer[..n].copy_from_slice(&held[..n]);
        held.drain(..n);
        Ok(n)
    }
}

#[async_trait::async_trait]
impl ReadAt for WholeBitrotReader {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        WholeBitrotReader::read_at_offset(self, buffer, offset).await
    }
}

// Returns whole-file bitrot reader.
pub(crate) fn new_whole_bitrot_reader(disk: Arc<dyn StorageAPI>, volume: &str, file_path: &str, verifier: BitrotVerifier, till_offset: i64) -> WholeBitrotReader {
    WholeBitrotReader {
        disk: disk,
        volume: volume.to_string(),
        file_path: file_path.to_string(),
        verifier: Some(verifier),
        till_offset: till_offset,
        buf: None,
    }
}
