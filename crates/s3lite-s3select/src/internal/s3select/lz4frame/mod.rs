//! The LZ4 frame reader of S3 Select: a port of github.com/pierrec/lz4/v4 in its non concurrent mode, the way uses
//! it. The reader fills the caller's buffer across blocks, reads its source in the small pieces the code does (a
//! block at a time, no read ahead), words every error like the code (checksum errors print both sums) and keeps the
//! state machine whose sticky error reads "newState: ..." / "...[readState]". DOS-83.

mod constants;
mod listed_plain;
mod xxh32;
mod frame;
mod st;
mod blk;
mod lz4_reader;
mod lz4_reader_close_reset;

#[cfg(test)]
pub(crate) use listed_plain::checksum_zero;
pub(crate) use xxh32::Xxh32;
pub(crate) use lz4_reader::Lz4Reader;

