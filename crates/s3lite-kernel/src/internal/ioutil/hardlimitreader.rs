//! PORT OF go-src/internal/ioutil/hardlimitreader.go (56 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;

use s3lite_gostd::vendor::errors;

// OwnedError - type-preserving copy of an error value we only hold by reference (anyhow::Error is not Clone).
// Replaces the lossy `anyhow!("{}", err)` idiom: errors registered with errors::RegisterCloneable keep their concrete
// type, io errors their kind/errno, everything else its message chain. Lives here (s3.lite-kernel) so that internal/* and
// madmin can use it without each taking a dependency on the vendor::errors shim.
pub fn OwnedError<T: errors::ErrCopy + ?Sized>(e: &T) -> anyhow::Error {
    errors::OwnedErr(e)
}

// HardLimitReader returns a Reader that reads from r
// but returns an error if the source provides more data than allowed.
// This means the source *will* be overread unless EOF is returned prior.
// The underlying implementation is a *HardLimitedReader.
// This will ensure that at most n bytes are returned and EOF is reached.
pub fn HardLimitReader(r: Box<dyn Read + Send>, n: i64) -> Box<dyn Read + Send> {
    Box::new(HardLimitedReader { R: r, N: n })
}

// A HardLimitedReader reads from R but limits the amount of
// data returned to just N bytes. Each call to Read
// updates N to reflect the new amount remaining.
// Read returns EOF when N <= 0 or when the underlying R returns EOF.
pub struct HardLimitedReader {
    pub R: Box<dyn Read + Send>, // underlying reader
    pub N: i64,                  // max bytes remaining
}

impl HardLimitedReader {
    pub fn Read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        if self.N < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, HardLimitError::Overread.to_string()));
        }
        let n = self.R.read(p)?;
        self.N -= n as i64;
        if self.N < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, HardLimitError::Overread.to_string()));
        }
        Ok(n)
    }
}

impl Read for HardLimitedReader {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.Read(p)
    }
}

// Failure of the hard limit reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum HardLimitError {
    /// ErrOverread is returned to the reader when the hard limit of HardLimitReader is exceeded.
    #[error("input provided more bytes than specified")]
    Overread,
}
