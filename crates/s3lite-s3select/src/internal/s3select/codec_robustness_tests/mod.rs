//! The decompressors on streams of every shape they accept, and on every single-bit damage and every cut of them: a damaged
//! stream never panics, never hangs, and when it still decodes it gives back the original data (the formats carry
//! checksums), and the shapes the Go test vectors do not have (blocks that depend on each other, legacy and skippable
//! LZ4 frames, a block magic inside a BZIP2 block, ...) decode to what they were made from.

mod decode;
mod decode_lz4;
mod constants;
mod lz4_block;
mod lz4_options;

pub(super) use decode_lz4::{lz4_decode, lz4_frame, read_all};
pub(super) use constants::{LZ4_LEGACY_MAGIC, LZ4_MAGIC, LZ4_SKIPPABLE_MAGIC};
pub(super) use lz4_block::Lz4Block;
pub(super) use lz4_options::Lz4Options;

use decode::{Decode};
use decode_lz4::{lz4_length_extension};
use constants::{BZIP2_MAGIC_IN_BLOCK, BZIP2_MULTI_BLOCK, BZIP2_SMALL};
