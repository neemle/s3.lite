//! The persisted cache stream (S2 compressed msgp: version, then `true, name, metadata` per entry, `false` at the end):
//! writer and reader contract, truncation and corruption, the block writer, and the reference-written golden stream.

mod stream_an;
mod block_writer;

