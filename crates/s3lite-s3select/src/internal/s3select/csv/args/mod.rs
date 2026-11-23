//! PORT OF go-src/internal/s3select/csv/args.go (212 lines)

#![warn(unused_must_use)]

mod constants;
mod file_header_info;
mod reader_args;
mod nonempty_char;
mod writer_args;
mod sub_reader_args_de;
mod sub_writer_args_de;

pub(crate) use file_header_info::FileHeaderInfo;
pub(crate) use reader_args::ReaderArgs;
pub(crate) use writer_args::WriterArgs;

use constants::{DEFAULT_COMMENT_CHARACTER, DEFAULT_FIELD_DELIMITER, DEFAULT_QUOTE_CHARACTER, DEFAULT_RECORD_DELIMITER, NO_QUOTE_CHARACTER};
use nonempty_char::{set_first_char, set_if_nonempty, single_char_or};
use sub_reader_args_de::{SubReaderArgsDe};
use sub_writer_args_de::{SubWriterArgsDe};
