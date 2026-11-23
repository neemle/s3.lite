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

// ---------------------------------------------------------------------------
// The CRC flavours as incremental hashers (Go hash/crc32 and hash/crc64; no counterpart in the sha2 family).
// ---------------------------------------------------------------------------
#[derive(Clone, Copy)]
pub(crate) enum CrcKind {
    Ieee,
    Castagnoli,
    Nvme,
}

impl CrcKind {
// The size of the checksum in bytes.
    pub(super) fn size(self) -> usize {
        match self {
            CrcKind::Ieee | CrcKind::Castagnoli => 4,
            CrcKind::Nvme => 8,
        }
    }
}
