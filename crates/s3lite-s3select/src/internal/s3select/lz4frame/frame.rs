use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::lz4frame::constants::{LEGACY_BLOCK, LEGACY_BOUND, MAGIC_LEGACY};
use crate::internal::s3select::lz4frame::xxh32::Xxh32;

// the frame
pub(super) struct Frame {
    pub(super) magic: u32,
    pub(super) flags: u16,
    pub(super) content_size: u64,
    pub(super) checksum: Xxh32,
    pub(super) size: u64,
}

impl Frame {
pub(super) fn content_checksum(&self) -> bool {
        self.flags >> 2 & 1 != 0
    }

pub(super) fn has_size(&self) -> bool {
        self.flags >> 3 & 1 != 0
    }

pub(super) fn block_checksum(&self) -> bool {
        self.flags >> 4 & 1 != 0
    }

pub(super) fn independent(&self) -> bool {
        self.flags >> 5 & 1 != 0
    }

pub(super) fn legacy(&self) -> bool {
        self.magic == MAGIC_LEGACY
    }

// the uncompressed block size of the frame; legacy frames have no descriptor and use 8 MiB
    pub(super) fn block_size(&self) -> usize {
        if self.legacy() {
            return LEGACY_BLOCK;
        }
        match self.flags >> 12 & 7 {
            4 => 64 << 10,
            5 => 256 << 10,
            6 => 1 << 20,
            _ => 4 << 20,
        }
    }

pub(super) fn block_cap(&self) -> usize {
        if self.legacy() {
            LEGACY_BOUND
        } else {
            self.block_size()
        }
    }
}
