//! The gzip reader and its deflate decoder on what the Go vectors do not have: streams of several windows and blocks (matches
//! across the end of the window, stored blocks longer than it, more than the blocks the reader runs ahead), a distance tree
//! without codes, a code that is not there, the header checksum, a source that fails or is interrupted, and the ways
//! of reading a gzip reader.

mod gzip_decode;
mod bits;
mod flaky;

use bits::{Bits};
use flaky::{Flaky};
