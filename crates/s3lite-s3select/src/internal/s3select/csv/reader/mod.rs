//! PORT OF go-src/internal/s3select/csv/reader.go (369 lines)

#![warn(unused_must_use)]

mod eof_read;
mod shared_rc;
mod bufio_err;
mod bufio_reader;
mod reader;
mod queue_item;
mod new_csv_reader;
mod splitter;
mod block_parser;
mod constants;

pub(crate) use eof_read::{bufio_new_reader_size, io_eof, new_reader, next_split};
pub use eof_read::is_eof;
pub(crate) use bufio_err::BufioErr;
pub(crate) use bufio_reader::BufioReader;
pub use reader::Reader;
pub(crate) use queue_item::QueueItem;
pub(crate) use new_csv_reader::NewCsvReader;
pub(crate) use constants::{CSV_SPLIT_SIZE, MAX_CHARS_PER_RECORD};

use eof_read::{read_all_records};
use shared_rc::{SharedRC};
use splitter::{Splitter};
use block_parser::{BlockParser};
