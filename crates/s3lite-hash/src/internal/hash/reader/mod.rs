//! PORT OF go-src/internal/hash/reader.go (403 lines)

#![warn(unused_must_use)]

mod any_reader;
mod plain_reader;
mod async_adapter;
mod read_reader;
mod sync_adapter;
mod etag_wrap_reader;
mod etag_reader;
mod shared_any;
mod reader;
mod reader_state;
mod options;
mod plain_reader2;
mod invalid_checksum_error;
mod constants;
mod reader_ptr;
mod arc_reader_io;

pub use any_reader::AnyReader;
pub use plain_reader::PlainReader;
pub(crate) use async_adapter::AsyncAdapter;
pub use read_reader::{create_reader, new_reader};
pub use sync_adapter::SyncAdapter;
pub(crate) use etag_wrap_reader::EtagWrapReader;
pub use etag_reader::EtagReader;
pub(crate) use shared_any::SharedAny;
pub use reader::Reader;
pub(crate) use reader_state::ReaderState;
pub use options::Options;
pub(crate) use plain_reader2::PlainReader2;
pub use invalid_checksum_error::InvalidChecksumError;
pub use constants::ERR_INVALID_CHECKSUM;
pub use reader_ptr::ReaderPtr;
pub use arc_reader_io::ArcReaderIo;

use read_reader::{classify_read, map_read_error, read_blocking};
