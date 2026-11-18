//! PORT OF go-src/internal/ioutil/hardlimitreader.go (56 lines)
#![warn(unused_must_use)]
use std::io::Read;


// HardLimitReader returns a Reader that reads from r
// but returns an error if the source provides more data than allowed.
// This means the source *will* be overread unless EOF is returned prior.
// The underlying implementation is a *HardLimitedReader.
// This will ensure that at most n bytes are returned and EOF is reached.
pub fn hard_limit_reader(reader: Box<dyn Read + Send>, n: i64) -> Box<dyn Read + Send> {
    Box::new(HardLimitedReader { reader: reader, n: n })
}

// A HardLimitedReader reads from R but limits the amount of
// data returned to just N bytes. Each call to Read
// updates N to reflect the new amount remaining.
// Read returns EOF when N <= 0 or when the underlying R returns EOF.
pub(crate) struct HardLimitedReader {
    pub reader: Box<dyn Read + Send>, // underlying reader
    pub n: i64,                  // max bytes remaining
}

impl HardLimitedReader {
    pub fn read_into(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.n < 0 {
            return Err(std::io::Error::other(HardLimitError::Overread));
        }
        let n = self.reader.read(buffer)?;
        self.n -= n as i64;
        if self.n < 0 {
            return Err(std::io::Error::other(HardLimitError::Overread));
        }
        Ok(n)
    }
}

impl Read for HardLimitedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.read_into(buffer)
    }
}

// Failure of the hard limit reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum HardLimitError {
    /// ErrOverread is returned to the reader when the hard limit of HardLimitReader is exceeded.
    #[error("input provided more bytes than specified")]
    Overread,
}
