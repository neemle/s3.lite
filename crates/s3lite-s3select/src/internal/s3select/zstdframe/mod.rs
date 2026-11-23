//! The ZSTD reader of S3 Select (klauspost/compress/zstd with WithDecoderConcurrency(2) and a 64 MiB window): the frame
//! and block framing is parsed here exactly like klauspost does (the same pieces are read from the source, the same
//! errors with the same texts and the same order), the content of every block is decoded by libzstd. So a frame that is
//! cut or has a bad checksum ends like it does in Go: the blocks before the damage are delivered, a last block that is
//! lost with its checksum is not, a block whose checksum is bad is delivered and followed by the error. Errors inside
//! the entropy coded data of a block are libzstd's (klauspost words them differently). DOS-83.

mod constants;
mod other_libzstd;
mod frame;
mod hdr;
mod zstd_reader;

pub(crate) use zstd_reader::ZstdReader;

use constants::{FCS_UNKNOWN, MAX_COMPRESSED_BLOCK, MAX_DECODED, MAX_WINDOW, MIN_WINDOW};
use other_libzstd::{libzstd_header, other, zstd_err};
use frame::{Frame};
use hdr::{Hdr};
