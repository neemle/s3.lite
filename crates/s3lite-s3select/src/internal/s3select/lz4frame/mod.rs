//! The LZ4 frame reader of S3 Select: a port of github.com/pierrec/lz4/v4 (reader.go, internal/lz4stream,
//! internal/xxh32 and the portable block decoder) in its non concurrent mode, the way progress.go uses it. The reader
//! fills the caller's buffer across blocks, reads its source in the small pieces the Go code does (a block at a time,
//! no read ahead), words every error like the Go code (checksum errors print both sums) and keeps the state machine
//! whose sticky error reads "newState: ..." / "...[readState]". DOS-83.

mod constants;
mod listed_plain;
mod xxh32;
mod frame;
mod st;
mod blk;
mod lz4_reader;
mod lz4_reader_close_reset;

pub(crate) use listed_plain::checksum_zero;
pub(crate) use xxh32::Xxh32;
pub(crate) use lz4_reader::Lz4Reader;

use constants::{DESCRIPTOR_RESERVED, ERR_BAD_MAGIC, ERR_BLOCK_CHECKSUM, ERR_BLOCK_SIZE, ERR_CONTENT_SIZE, ERR_DESCRIPTOR, ERR_FRAME_CHECKSUM, ERR_HEADER_CHECKSUM, ERR_INVALID_SOURCE, LEGACY_BLOCK, LEGACY_BOUND, MAGIC, MAGIC_LEGACY, P1, P2, P3, P4, P5, SKIP_MAGIC};
use listed_plain::{avalanche, decode_block, listed, mix_tail, plain, round, unexpected_eof, word};
use frame::{Frame};
use st::{St};
use blk::{Blk};
