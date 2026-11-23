use crate::internal::s3select::lz4frame::checksum_zero;
use crate::internal::s3select::{Bzip2Reader, Lz4Reader, ZstdReader, gzip_new_reader};
use std::io::{Cursor, Read, Write};

// ---- lz4

pub(in super::super) const LZ4_MAGIC: u32 = 0x184D_2204;

pub(in super::super) const LZ4_LEGACY_MAGIC: u32 = 0x184C_2102;

pub(in super::super) const LZ4_SKIPPABLE_MAGIC: u32 = 0x184D_2A50;

// ---- bzip2

pub(super) const BZIP2_MULTI_BLOCK: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/multi_block.bz2");

pub(super) const BZIP2_MAGIC_IN_BLOCK: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/magic_in_block.bz2");

pub(super) const BZIP2_SMALL: &[u8] = include_bytes!("../../../../tests/fixtures/bzip2/small.bz2");
