//! The BZIP2 reader on the streams the reference vectors do not have: concatenated streams (empty ones, ones that end at
//! every bit offset), a window of more than 930 KiB, runs, a stream without a block, damaged headers, a source that fails;
//! and the bit search and the bit writer against a bit by bit reference.

mod constants;
mod block_stream;
mod that_stream;
mod flaky;

