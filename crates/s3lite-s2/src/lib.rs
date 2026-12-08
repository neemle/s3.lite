//! s3lite-s2: klauspost/compress S2 (and Snappy) stream and block codec; rank R0, a wire/disk boundary: compressed object
//! data and the persisted metacache stream.
//!
//! Stream framing (S2 and Snappy identifiers, compressed/uncompressed/padding/index/skippable chunks), block decoding
//! (incl. S2 repeat codes and 4-byte offsets), the S2 index (`Index::load`/`find`, the compact `remove_index_headers`
//! form) and a native block encoder (S2 repeat and long-offset codes) are implemented. The encoder output is accepted by
//! every reference s2/snappy decoder but is not byte-identical with the encoder (nothing stored on disk hashes the
//! compressed bytes). Writer block boundaries, index entries and padding follow the reference.
//!
//! `new_reader(r, opts)` is the async form used by the object reader; the `std::io::Read` form (used by the metacache
//! stream) is `new_reader_sync(r)`.
#![warn(unused_must_use)]
mod block;
mod decoder;
mod encoder;
mod format;
mod index;
mod reader;
mod writer;
#[cfg(test)]
mod tests;

pub use block::{decode_value, encode_value};
pub use decoder::{reader_ignore_stream_identifier, reader_max_block_size, ReaderOption};
pub use index::{remove_index_headers, restore_index_headers, Index};
pub use reader::{new_reader, new_reader_sync, new_reader_sync_opts, Reader, ReaderSync};
pub use writer::{new_writer, writer_better_compression, writer_block_size, writer_concurrency, writer_padding, writer_padding_seed, Writer, WriterOption};
