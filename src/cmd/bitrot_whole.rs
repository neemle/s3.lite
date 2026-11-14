//! PORT OF go-src/cmd/bitrot-whole.go (91 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context;
use crate::vendor::hash;
use crate::vendor::io;

// Implementation to calculate bitrot for the whole file.
pub struct wholeBitrotWriter {
    pub disk: Arc<dyn StorageAPI>,
    pub volume: String,
    pub filePath: String,
    pub shardSize: i64, // This is the shard size of the erasure logic
    pub Hash: Box<dyn hash::Hash>, // For bitrot hash (embedded hash.Hash)
}

impl wholeBitrotWriter {
    pub async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.disk.AppendFile(&context::TODO(), self.volume.to_string(), self.filePath.to_string(), p.to_vec()).await?;
        self.Hash.Write(p)?;
        Ok(p.len())
    }

    pub async fn Close(&mut self) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl io::Writer for wholeBitrotWriter {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        wholeBitrotWriter::Write(self, p).await
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_closer(&mut self) -> Option<&mut dyn io::Closer> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl io::Closer for wholeBitrotWriter {
    async fn Close(&mut self) -> Result<()> {
        wholeBitrotWriter::Close(self).await
    }
}

// Returns whole-file bitrot writer.
pub fn newWholeBitrotWriter(disk: Arc<dyn StorageAPI>, volume: &str, filePath: &str, algo: BitrotAlgorithm, shardSize: i64) -> wholeBitrotWriter {
    wholeBitrotWriter { disk: disk, volume: volume.to_string(), filePath: filePath.to_string(), shardSize: shardSize, Hash: algo.New() }
}

// Implementation to verify bitrot for the whole file.
pub struct wholeBitrotReader {
    pub disk: Arc<dyn StorageAPI>,
    pub volume: String,
    pub filePath: String,
    pub verifier: Option<BitrotVerifier>, // Holds the bit-rot info
    pub tillOffset: i64, // Affects the length of data requested in disk.ReadFile depending on Read()'s offset
    pub buf: Option<Vec<u8>>, // Holds bit-rot verified data
}

impl wholeBitrotReader {
    pub async fn ReadAt(&mut self, buf: &mut [u8], offset: i64) -> Result<usize> {
        if self.buf.is_none() {
            let mut b = vec![0u8; (self.tillOffset - offset) as usize];
            self.disk.ReadFile(&context::TODO(), StoragePath::new(self.volume.to_string(), self.filePath.to_string()), FileSlice { offset, buf: &mut b }, self.verifier.as_mut()).await?;
            self.buf = Some(b);
        }
        let held = self.buf.as_mut().unwrap();
        if held.len() < buf.len() {
            return Err(errLessData.clone().into());
        }
        let n = std::cmp::min(buf.len(), held.len());
        buf[..n].copy_from_slice(&held[..n]);
        held.drain(..n);
        Ok(n)
    }
}

#[async_trait::async_trait]
impl io::ReaderAt for wholeBitrotReader {
    async fn ReadAt(&mut self, buf: &mut [u8], offset: i64) -> Result<usize> {
        wholeBitrotReader::ReadAt(self, buf, offset).await
    }
    fn as_closer(&mut self) -> Option<&mut dyn io::Closer> {
        None
    }
}

// Returns whole-file bitrot reader.
pub fn newWholeBitrotReader(disk: Arc<dyn StorageAPI>, volume: &str, filePath: &str, algo: BitrotAlgorithm, tillOffset: i64, sum: Vec<u8>) -> wholeBitrotReader {
    wholeBitrotReader {
        disk: disk,
        volume: volume.to_string(),
        filePath: filePath.to_string(),
        verifier: Some(BitrotVerifier { algorithm: algo, sum: sum }),
        tillOffset: tillOffset,
        buf: None,
    }
}
