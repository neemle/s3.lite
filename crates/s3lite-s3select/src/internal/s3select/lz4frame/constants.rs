use crate::internal::s3select::comperr::CompErr;
use std::io::Read;

pub(super) const MAGIC: u32 = 0x184D2204;

pub(super) const SKIP_MAGIC: u32 = 0x184D2A50;

pub(super) const MAGIC_LEGACY: u32 = 0x184C2102;

pub(super) const LEGACY_BLOCK: usize = 8 << 20;

pub(super) const LEGACY_BOUND: usize = LEGACY_BLOCK + LEGACY_BLOCK / 255 + 16;

pub(super) const DESCRIPTOR_RESERVED: u16 = 1 << 1 | 0xF << 8 | 1 << 15;

// lz4errors
pub(super) const ERR_INVALID_SOURCE: &str = "lz4: invalid source or destination buffer too short";

pub(super) const ERR_BAD_MAGIC: &str = "lz4: bad magic number";

pub(super) const ERR_HEADER_CHECKSUM: &str = "lz4: invalid header checksum";

pub(super) const ERR_BLOCK_CHECKSUM: &str = "lz4: invalid block checksum";

pub(super) const ERR_FRAME_CHECKSUM: &str = "lz4: invalid frame checksum";

pub(super) const ERR_BLOCK_SIZE: &str = "lz4: invalid block size";

pub(super) const ERR_DESCRIPTOR: &str = "lz4: invalid or unsupported frame descriptor";

pub(super) const ERR_CONTENT_SIZE: &str = "lz4: content size mismatch";

pub(super) const P1: u32 = 2654435761;

pub(super) const P2: u32 = 2246822519;

pub(super) const P3: u32 = 3266489917;

pub(super) const P4: u32 = 668265263;

pub(super) const P5: u32 = 374761393;
