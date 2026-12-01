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

#[cfg(test)]
mod writer_args_tests;

