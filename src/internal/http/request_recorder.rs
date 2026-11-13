//! PORT OF go-src/internal/http/request-recorder.go (72 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use std::io::Read;
use crate::internal::ioutil::IoCloser;

// RequestRecorder - records the
// of a given io.Reader
pub struct RequestRecorder {
    // Data source to record
    pub Reader: Box<dyn Read + Send>,
    // Response body should be logged
    pub LogBody: bool,

    // internal recording buffer
    pub buf: Vec<u8>,
    // total bytes read including header size
    pub bytesRead: usize,
}

impl RequestRecorder {
    // Close is a no operation closer
    pub fn Close(&mut self) -> Result<()> {
        // no-op
        Ok(())
    }

    // Read reads from the internal reader and counts/save the body in the memory
    pub fn Read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        let n = self.Reader.read(p)?;
        self.bytesRead += n;

        if self.LogBody {
            self.buf.extend_from_slice(&p[..n]);
        }
        Ok(n)
    }

    // Size returns the body size if the currently read object
    pub fn Size(&self) -> usize {
        self.bytesRead
    }

    // Data returns the bytes that were recorded.
    pub fn Data(&self) -> &[u8] {
        // If body logging is enabled then we return the actual body
        if self.LogBody {
            return &self.buf;
        }
        // ... otherwise we return <BLOB> placeholder
        blobBody
    }
}

impl Read for RequestRecorder {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.Read(p)
    }
}

impl IoCloser for RequestRecorder {
    fn Close(&mut self) -> Result<()> {
        RequestRecorder::Close(self)
    }
}

// SAFETY: Go shares these values across goroutines by pointer; every mutating method takes `&mut self`
// (callers serialize access), and no `&self` method touches the boxed non-`Sync` trait objects.
unsafe impl Sync for RequestRecorder {}
