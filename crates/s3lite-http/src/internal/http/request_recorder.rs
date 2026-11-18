//! PORT OF go-src/internal/http/request-recorder.go (72 lines)
#![warn(unused_must_use)]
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
    pub reader: Box<dyn Read + Send>,
    stats: Arc<RequestStats>,
}

// RequestStats is the part of a RequestRecorder that is shared with the trace context.
#[derive(Default)]
pub struct RequestStats {
    // Response body should be logged
    log_body: std::sync::atomic::AtomicBool,
    // internal recording buffer
    buf: parking_lot::Mutex<Vec<u8>>,
    // total bytes read including header size
    bytes_read: std::sync::atomic::AtomicUsize,
}

impl RequestStats {
    // SetLogBody turns recording of the request body on or off.
    pub fn set_log_body(&self, log_body: bool) {
        self.log_body.store(log_body, std::sync::atomic::Ordering::SeqCst);
    }

    // Size returns the body size if the currently read object
    pub fn size(&self) -> usize {
        self.bytes_read.load(std::sync::atomic::Ordering::SeqCst)
    }

    // Data returns the bytes that were recorded.
    pub fn data(&self) -> Vec<u8> {
        // If body logging is enabled then we return the actual body
        if self.log_body.load(std::sync::atomic::Ordering::SeqCst) {
            return self.buf.lock().clone();
        }
        // ... otherwise we return <BLOB> placeholder
        BLOB_BODY.to_vec()
    }

    fn record(&self, chunk: &[u8]) {
        self.bytes_read.fetch_add(chunk.len(), std::sync::atomic::Ordering::SeqCst);
        if self.log_body.load(std::sync::atomic::Ordering::SeqCst) {
            self.buf.lock().extend_from_slice(chunk);
        }
    }
}

// NewRequestRecorder - wraps r, recording what is read from it.
pub fn new_request_recorder(inner: Box<dyn Read + Send>) -> RequestRecorder {
    RequestRecorder { reader: inner, stats: Arc::new(RequestStats::default()) }
}

impl RequestRecorder {
    // Stats returns the shared half (what the trace context holds).
    pub fn stats(&self) -> Arc<RequestStats> {
        self.stats.clone()
    }

    // Close is a no operation closer
    pub fn close(&mut self) -> Result<()> {
        // no-op
        Ok(())
    }

    // Read reads from the internal reader and counts/save the body in the memory
    pub fn read_into(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let n = self.reader.read(buffer)?;
        self.stats.record(&buffer[..n]);
        Ok(n)
    }

    // Size returns the body size if the currently read object
    pub fn size(&self) -> usize {
        self.stats.size()
    }

    // Data returns the bytes that were recorded.
    pub fn data(&self) -> Vec<u8> {
        self.stats.data()
    }
}

impl Read for RequestRecorder {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.read_into(buffer)
    }
}

impl IoCloser for RequestRecorder {
    fn close(&mut self) -> Result<()> {
        RequestRecorder::close(self)
    }
}
