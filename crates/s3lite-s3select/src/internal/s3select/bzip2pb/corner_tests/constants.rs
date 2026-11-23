use crate::internal::s3select::bzip2pb::bitstream::{
    BLOCK_MAGIC, BitWriter, EOS_MAGIC, find_trailing_magic_and_crc, scan, shift_right,
};
use crate::internal::s3select::bzip2pb::scanner::Scanner;
use crate::internal::s3select::bzip2pb::Bzip2Reader;
use std::io::{Cursor, Read};

pub(super) const MULTI_BLOCK: &[u8] = include_bytes!("../../../../../tests/fixtures/bzip2/multi_block.bz2");

pub(super) const SMALL: &[u8] = include_bytes!("../../../../../tests/fixtures/bzip2/small.bz2");

pub(super) const RUNS: &[u8] = include_bytes!("../../../../../tests/fixtures/bzip2/runs.bz2");

pub(super) const EMPTY: &[u8] = include_bytes!("../../../../../tests/fixtures/bzip2/empty.bz2");

// ---- streams that end inside of a byte, a scan that fails after many blocks, what looks like the start of a block

pub(super) const ODD_EQUAL: &[u8] = include_bytes!("../../../../../tests/fixtures/bzip2/odd_equal.bz2");

pub(super) const ODD_DIFFER: &[u8] = include_bytes!("../../../../../tests/fixtures/bzip2/odd_differ.bz2");
