//! The BZIP2 reader on the streams the Go vectors do not have: concatenated streams (empty ones, ones that end at every bit
//! offset), a window of more than 930 KiB, runs, a stream without a block, damaged headers, a source that fails; and the bit
//! search and the bit writer against a bit by bit reference.

mod constants;
mod block_stream;
mod that_stream;
mod flaky;

use constants::{EMPTY, MULTI_BLOCK, ODD_DIFFER, ODD_EQUAL, RUNS, SMALL};
use block_stream::{decode, error_of};
use flaky::{Flaky};
