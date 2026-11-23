//! github.com/cosnicolaou/pbzip2/internal/bzip2: the decoder of ONE bzip2 block (a fork of compress/bzip2 with a
//! prefetching bit reader). It is a line by line port so that damaged data ends in the same error text, or in the same
//! garbage, as in Go: a bit reader that runs out of data keeps answering zeros and nobody checks its error. DOS-83.

mod constants;
mod tree_read;
mod length_decode;
mod bit_reader;
mod node;
mod tree;
mod code;
mod mtf;
mod crc;
mod block;
mod entropy;
mod decoded;

pub(crate) use length_decode::decompress_block;
pub(crate) use decoded::Decoded;

use constants::{FINAL_INVALID};
use tree_read::{crc_table, inverse_bwt, read_block, structural};
use bit_reader::{BitReader};
use node::{Node};
use tree::{Tree};
use code::{Code};
use mtf::{Mtf};
use crc::{Crc};
use block::{Block};
use entropy::{Entropy};
