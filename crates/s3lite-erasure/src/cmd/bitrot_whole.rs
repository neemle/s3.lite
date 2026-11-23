//! PORT OF go-src/cmd/bitrot-whole.go (91 lines)
//!
//! Whole-file bitrot: one hash over the whole shard file, kept in xl.meta. Only the reader exists: the engine writes
//! every new shard file with streaming bitrot, and objects written by older servers are verified here.
#![warn(unused_must_use)]
use async_trait::async_trait;
use crate::cmd::bitrot::ReadAt;
use s3lite_ports::ports::storage::{FileSlice, StorageAPI, StoragePath};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::erasure::BitrotVerifier;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;

// Implementation to verify bitrot for the whole file.
pub(crate) struct WholeBitrotReader {
    disk: Arc<dyn StorageAPI>,
    volume: String,
    file_path: String,
    verifier: BitrotVerifier, // Holds the bit-rot info
    till_offset: i64, // Affects the length of data requested in disk.ReadFile depending on Read()'s offset
    buf: Option<Vec<u8>>, // Holds bit-rot verified data
}

impl WholeBitrotReader {
    // Reads the rest of the file from `offset` and verifies it against the recorded sum.
    async fn load(&mut self, offset: i64) -> Result<Vec<u8>> {
        let mut data = vec![0u8; (self.till_offset - offset).max(0) as usize];
        self.disk.read_file(&Ctx::background(), StoragePath::new(self.volume.to_string(), self.file_path.to_string()), FileSlice { offset, buf: &mut data }, Some(&mut self.verifier)).await?;
        Ok(data)
    }
}

#[async_trait::async_trait]
impl ReadAt for WholeBitrotReader {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        let mut held = match self.buf.take() {
            Some(held) => held,
            None => self.load(offset).await?,
        };
        if held.len() < buffer.len() {
            return Err(StorageError::LessData.into());
        }
        buffer.copy_from_slice(&held[..buffer.len()]);
        held.drain(..buffer.len());
        self.buf = Some(held);
        Ok(buffer.len())
    }

    // the verified bytes are dropped: the next read verifies the file again
    async fn close(&mut self) {
        self.buf = None;
    }
}

// Returns whole-file bitrot reader.
pub(crate) fn new_whole_bitrot_reader(disk: Arc<dyn StorageAPI>, volume: &str, file_path: &str, verifier: BitrotVerifier, till_offset: i64) -> WholeBitrotReader {
    WholeBitrotReader { disk, volume: volume.to_string(), file_path: file_path.to_string(), verifier, till_offset, buf: None }
}
