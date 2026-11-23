use base64::Engine as _;
use crate::internal::headers as xhttp;
use crate::prelude::{Error, Result};
use sha2::digest::{DynDigest, InvalidBufferSize};
use tokio_util::sync::CancellationToken;
use crate::internal::hash::sha256;
use crate::internal::hash::errors::ChecksumMismatch;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::hash::crc::CRC64_TABLE;
use crate::internal::hash::reader::ERR_INVALID_CHECKSUM;
use crate::internal::hash::checksum::algorithm_checksum::crc64_update;
use crate::internal::hash::checksum::crc_kind::CrcKind;

// The CRC of everything written so far (zero before the first write).
#[derive(Clone)]
pub(crate) struct CrcHasher {
    pub(super) kind: CrcKind,
    pub(super) state: u64,
}

impl CrcHasher {
pub(crate) fn new(kind: CrcKind) -> Self {
        CrcHasher { kind, state: 0 }
    }
}

impl DynDigest for CrcHasher {
    fn update(&mut self, data: &[u8]) {
        self.state = match self.kind {
            CrcKind::Ieee => {
                let mut hasher = crc32fast::Hasher::new_with_initial(self.state as u32);
                hasher.update(data);
                u64::from(hasher.finalize())
            }
            CrcKind::Castagnoli => u64::from(crc32c::crc32c_append(self.state as u32, data)),
            CrcKind::Nvme => crc64_update(self.state, data),
        };
    }
    fn finalize_into(self, buffer: &mut [u8]) -> std::result::Result<(), InvalidBufferSize> {
        let size = self.kind.size();
        if buffer.len() != size {
            return Err(InvalidBufferSize);
        }
        buffer.copy_from_slice(&self.state.to_be_bytes()[8 - size..]);
        Ok(())
    }
    fn finalize_into_reset(&mut self, buffer: &mut [u8]) -> std::result::Result<(), InvalidBufferSize> {
        self.clone().finalize_into(buffer)?;
        self.state = 0;
        Ok(())
    }
    fn reset(&mut self) {
        self.state = 0;
    }
    fn output_size(&self) -> usize {
        self.kind.size()
    }
    fn box_clone(&self) -> Box<dyn DynDigest> {
        Box::new(self.clone())
    }
}
