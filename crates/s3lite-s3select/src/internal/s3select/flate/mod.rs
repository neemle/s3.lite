//! Port of the inflate half of github.com/klauspost/compress/flate v1.20.4 (inflate.go, dict_decoder.go and the bufio
//! variant of inflate_gen.go) as pgzip uses it for S3 Select: the same state machine, the same read granularity of the
//! input (one byte at a time out of a bufio.Reader) and so the same `CorruptInputError` offsets, the same data flushed
//! before an error, and the same quirks (an empty distance tree keeps the table of the previous block). DOS-83.

mod br;
mod f_err;
mod eof_read;
mod constants;
mod huff;
mod dict;
mod step;
mod which;
mod inflate;
mod inflate_read_copy;

pub(crate) use br::Br;
pub(crate) use f_err::FErr;
pub(crate) use eof_read::{read_byte, read_full};
pub(crate) use inflate::Inflate;

use eof_read::{fixed_decoder, no_eof};
use constants::{CHUNK_BITS, CODE_ORDER, COUNT_MASK, DEC_CODE_TO_LEN, HIST_SIZE, MAX_NUM_DIST, MAX_NUM_LIT, NUM_CHUNKS, NUM_CODES, VALUE_SHIFT};
use huff::{Huff};
use dict::{Dict};
use step::{Step};
use which::{Which};
