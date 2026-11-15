//! PORT OF go-src/internal/http/request-recorder.go (72 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;
use crate::internal::ioutil::IoCloser;

// RequestRecorder - records the
// of a given io.Reader
//
// Go shares the *RequestRecorder between the reader chain and the trace context. The reader half (this type,
// owned by the request body replacement) does the reading and records into `RequestStats`, the shared half that
// the trace context keeps; all state changed or read through the shared half is behind its own lock.
pub struct RequestRecorder {
    // Data source to record
    pub Reader: Box<dyn Read + Send>,
    stats: Arc<RequestStats>,
}

// RequestStats is the part of a RequestRecorder that is shared with the trace context.
#[derive(Default)]
pub struct RequestStats {
    // Response body should be logged
    LogBody: std::sync::atomic::AtomicBool,
    // internal recording buffer
    buf: parking_lot::Mutex<Vec<u8>>,
    // total bytes read including header size
    bytesRead: std::sync::atomic::AtomicUsize,
}

impl RequestStats {
    // SetLogBody turns recording of the request body on or off.
    pub fn SetLogBody(&self, logBody: bool) {
        self.LogBody.store(logBody, std::sync::atomic::Ordering::SeqCst);
    }

    // Size returns the body size if the currently read object
    pub fn Size(&self) -> usize {
        self.bytesRead.load(std::sync::atomic::Ordering::SeqCst)
    }

    // Data returns the bytes that were recorded.
    pub fn Data(&self) -> Vec<u8> {
        // If body logging is enabled then we return the actual body
        if self.LogBody.load(std::sync::atomic::Ordering::SeqCst) {
            return self.buf.lock().clone();
        }
        // ... otherwise we return <BLOB> placeholder
        blobBody.to_vec()
    }

    fn record(&self, p: &[u8]) {
        self.bytesRead.fetch_add(p.len(), std::sync::atomic::Ordering::SeqCst);
        if self.LogBody.load(std::sync::atomic::Ordering::SeqCst) {
            self.buf.lock().extend_from_slice(p);
        }
    }
}

// NewRequestRecorder - wraps r, recording what is read from it.
pub fn NewRequestRecorder(r: Box<dyn Read + Send>) -> RequestRecorder {
    RequestRecorder { Reader: r, stats: Arc::new(RequestStats::default()) }
}

impl RequestRecorder {
    // Stats returns the shared half (what the trace context holds).
    pub fn Stats(&self) -> Arc<RequestStats> {
        self.stats.clone()
    }

    // Close is a no operation closer
    pub fn Close(&mut self) -> Result<()> {
        // no-op
        Ok(())
    }

    // Read reads from the internal reader and counts/save the body in the memory
    pub fn Read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        let n = self.Reader.read(p)?;
        self.stats.record(&p[..n]);
        Ok(n)
    }

    // Size returns the body size if the currently read object
    pub fn Size(&self) -> usize {
        self.stats.Size()
    }

    // Data returns the bytes that were recorded.
    pub fn Data(&self) -> Vec<u8> {
        self.stats.Data()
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
