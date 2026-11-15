//! PORT OF go-src/internal/hash/checker.go (70 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use parking_lot::Mutex as PMutex;
use sha2::digest::DynDigest;

use crate::internal::ioutil;

// io.Closer
pub trait Closer {
    fn Close(&mut self) -> Result<()>;
}

// io.ReadCloser
pub trait ReadCloser: Read + Closer + Send {}
impl<T: Read + Closer + Send> ReadCloser for T {}

// Shared handle so that both `c` (io.Closer) and `r` (io.Reader) can refer to the same rc, like in Go.
pub struct SharedReadCloser(pub Arc<PMutex<Box<dyn ReadCloser>>>);

impl Read for SharedReadCloser {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buf)
    }
}

// Checker allows to verify the checksum of a reader.
pub struct Checker {
    pub c: Arc<PMutex<Box<dyn ReadCloser>>>, // io.Closer
    pub r: Box<dyn Read + Send>,             // io.Reader
    pub h: Box<dyn DynDigest + Send>,        // hash.Hash

    pub want: Vec<u8>,
}

// NewChecker ensures that content with the specified length is read from rc.
// Calling Close on this will close upstream.
pub fn NewChecker(rc: Box<dyn ReadCloser>, h: Box<dyn DynDigest + Send>, wantSum: Vec<u8>, length: i64) -> Checker {
    let shared = Arc::new(PMutex::new(rc));
    Checker {
        c: shared.clone(),
        r: ioutil::HardLimitReader(Box::new(SharedReadCloser(shared)), length),
        h: h,
        want: wantSum,
    }
}

impl Read for Checker {
    // Read satisfies io.Reader
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        let res = self.r.read(p);
        let n = match &res {
            Ok(n) => *n,
            Err(_) => 0,
        };
        if n > 0 {
            self.h.update(&p[..n]);
        }
        // errors.Is(err, io.EOF): Rust signals EOF with Ok(0)
        let is_eof = matches!(&res, Ok(0)) && p.len() > 0;
        if is_eof {
            let got = self.h.box_clone().finalize().to_vec();
            if got != self.want {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, ErrInvalidChecksum.clone()));
            }
            return Ok(n);
        }
        res
    }
}

impl Checker {
    // Close satisfies io.Closer
    pub fn Close(&mut self) -> Result<()> {
        let err = self.c.lock().Close();
        if err.is_ok() {
            let got = self.h.box_clone().finalize().to_vec();
            if got != self.want {
                return Err(Error::from(ErrInvalidChecksum.clone()));
            }
        }
        err
    }
}

impl Closer for Checker {
    fn Close(&mut self) -> Result<()> {
        Checker::Close(self)
    }
}
