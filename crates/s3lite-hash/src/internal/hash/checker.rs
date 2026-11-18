//! PORT OF go-src/internal/hash/checker.go (70 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use parking_lot::Mutex as PMutex;
use sha2::digest::DynDigest;

use crate::internal::ioutil;

// io.Closer
pub trait Closer {
    fn close(&mut self) -> Result<()>;
}

// io.ReadCloser
pub trait ReadCloser: Read + Closer + Send {}
impl<T: Read + Closer + Send> ReadCloser for T {}

// Shared handle so that both `c` (io.Closer) and `r` (io.Reader) can refer to the same rc, like in Go.
pub(crate) struct SharedReadCloser(pub Arc<PMutex<Box<dyn ReadCloser>>>);

impl Read for SharedReadCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

// Checker allows to verify the checksum of a reader.
pub struct Checker {
    pub closer: Arc<PMutex<Box<dyn ReadCloser>>>, // io.Closer
    pub reader: Box<dyn Read + Send>,             // io.Reader
    pub hasher: Box<dyn DynDigest + Send>,        // hash.Hash

    pub want: Vec<u8>,
}

// NewChecker ensures that content with the specified length is read from rc.
// Calling Close on this will close upstream.
pub fn new_checker(rc: Box<dyn ReadCloser>, hasher: Box<dyn DynDigest + Send>, want_sum: Vec<u8>, length: i64) -> Checker {
    let shared = Arc::new(PMutex::new(rc));
    Checker {
        closer: shared.clone(),
        reader: ioutil::hard_limit_reader(Box::new(SharedReadCloser(shared)), length),
        hasher,
        want: want_sum,
    }
}

impl Read for Checker {
    // Read satisfies io.Reader
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let res = self.reader.read(buffer);
        let n = *res.as_ref().unwrap_or(&0);
        if n > 0 {
            self.hasher.update(&buffer[..n]);
        }
        // errors.Is(err, io.EOF): Rust signals EOF with Ok(0)
        let is_eof = matches!(&res, Ok(0)) && buffer.len() > 0;
        if is_eof {
            let got = self.hasher.box_clone().finalize().to_vec();
            if got != self.want {
                return Err(std::io::Error::other(ERR_INVALID_CHECKSUM.clone()));
            }
            return Ok(n);
        }
        res
    }
}

impl Checker {
    // Close satisfies io.Closer
    pub fn close(&mut self) -> Result<()> {
        let err = self.closer.lock().close();
        if err.is_ok() {
            let got = self.hasher.box_clone().finalize().to_vec();
            if got != self.want {
                return Err(Error::from(ERR_INVALID_CHECKSUM.clone()));
            }
        }
        err
    }
}

impl Closer for Checker {
    fn close(&mut self) -> Result<()> {
        Checker::close(self)
    }
}
