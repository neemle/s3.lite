use std::io::{BufRead, BufReader, Read};

/// The errors of the decompressor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FErr {
    /// io.EOF
    Eof,
    /// io.ErrUnexpectedEOF
    UnexpectedEof,
    /// flate.CorruptInputError(offset)
    Corrupt(i64),
    /// an error of the underlying reader
    Io(String),
}
