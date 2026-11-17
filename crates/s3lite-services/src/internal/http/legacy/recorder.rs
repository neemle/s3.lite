//! PORT OF go-src/internal/http/response-recorder.go (196 lines): the wrapper half. It traps the status code and the
//! body a shim `ResponseWriter` is given and reports them into the shared `ResponseStats` (the half the trace context
//! keeps).
use crate::vendor::net_http as nh;
use nh::{Flusher, Hijacker, ResponseWriter};
use s3lite_http::internal::http::ResponseStats;
use std::io::Read;
use std::sync::Arc;

type Result<T> = anyhow::Result<T>;

// ReaderFrom - stand-in for io.ReaderFrom.
pub trait ReaderFrom {
    fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64>;
}

// ResponseRecorder - is a wrapper to trap the http response status code and to record the response body
//
// Go shares the *ResponseRecorder between the writer chain and the trace context (which sets the body logging flags
// and later reads status, sizes and body). The writer half (this type) owns the wrapped ResponseWriter and is the
// one placed in the writer chain; everything the trace context touches lives in `ResponseStats`, shared through
// `Stats()` and guarded by its own lock (never held across a call into the wrapped writer).
pub struct ResponseRecorder {
    pub ResponseWriter: Box<dyn ResponseWriter>,
    // io.ReaderFrom: true when the wrapped ResponseWriter implements io.ReaderFrom
    // (Go stores the asserted interface value; here it is re-asserted on use).
    pub ReaderFrom: bool,

    stats: Arc<ResponseStats>,
}

// Failures of the response recorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RecorderError {
    /// ErrNotImplemented when a functionality is not implemented
    #[error("not implemented")]
    NotImplemented,
}

// NewResponseRecorder - returns a wrapped response writer to trap
// http status codes for auditing purposes.
pub fn NewResponseRecorder(w: Box<dyn ResponseWriter>) -> ResponseRecorder {
    ResponseRecorder { ResponseWriter: w, ReaderFrom: false, stats: Arc::new(ResponseStats::new()) }
}

impl ResponseRecorder {
    // Stats returns the shared half (what the trace context holds).
    pub fn Stats(&self) -> Arc<ResponseStats> {
        self.stats.clone()
    }

    // StatusCode is the status code written so far (200 until WriteHeader).
    pub fn StatusCode(&self) -> u16 {
        self.stats.StatusCode()
    }

    // SetLogErrBody turns body logging of 4xx or 5xx responses on or off.
    pub fn SetLogErrBody(&self, v: bool) {
        self.stats.SetLogErrBody(v)
    }

    // SetLogAllBody turns body logging of all responses on or off.
    pub fn SetLogAllBody(&self, v: bool) {
        self.stats.SetLogAllBody(v)
    }

    // Hijack - hijacks the underlying connection
    pub fn Hijack(&mut self) -> Result<(Box<dyn nh::UpgradedIo>, Vec<u8>)> {
        match self.ResponseWriter.as_hijacker() {
            Some(hj) => hj.Hijack(),
            None => Err(anyhow::anyhow!("response writer does not support hijacking. Type is {}", "dyn ResponseWriter")),
        }
    }

    // TTFB of the request - this function needs to be called
    // when the request is finished to provide accurate data
    pub fn TTFB(&self) -> std::time::Duration {
        self.stats.TTFB()
    }

    // ReadFrom implements support for calling internal io.ReaderFrom implementations
    // returns an error if the underlying ResponseWriter does not implement io.ReaderFrom
    pub fn ReadFrom(&mut self, _r: &mut dyn Read) -> Result<i64> {
        // net_http::ResponseWriter has no io.ReaderFrom assertion; always not implemented.
        Err(anyhow::Error::new(RecorderError::NotImplemented))
    }

    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        if !self.stats.headers_logged() {
            // We assume the response code to be '200 OK' when WriteHeader() is not called,
            // that way following Golang HTTP response behavior.
            self.WriteHeader(http::StatusCode::OK.as_u16() as i32);
        }
        let res = self.ResponseWriter.Write(p);
        self.stats.note_write(p, res.as_ref().map_or(0, |n| *n));
        res
    }

    // Body - Return response body.
    pub fn Body(&mut self) -> Vec<u8> {
        let hdr = self.ResponseWriter.Header().to_header_map();
        self.stats.Body(&hdr)
    }

    // WriteHeader - writes http status code
    pub fn WriteHeader(&mut self, code: i32) {
        if self.stats.headers_logged() {
            return;
        }
        let hdr = self.ResponseWriter.Header().clone();
        self.stats.note_header(code as u16, hdr.0.iter().map(|(k, v)| (k.as_str(), v.join(","))));
        self.ResponseWriter.WriteHeader(code);
    }

    // Flush - Calls the underlying Flush.
    pub fn Flush(&mut self) {
        if let Some(flusher) = self.ResponseWriter.as_flusher() {
            flusher.Flush();
        }
    }

    // Size - returns  the number of bytes written
    pub fn Size(&self) -> usize {
        self.stats.Size()
    }

    // HeaderSize - returns the number of bytes of response headers written
    pub fn HeaderSize(&self) -> usize {
        self.stats.HeaderSize()
    }
}

impl ResponseWriter for ResponseRecorder {
    fn Header(&mut self) -> &mut nh::Header {
        self.ResponseWriter.Header()
    }
    fn Write(&mut self, p: &[u8]) -> Result<usize> {
        ResponseRecorder::Write(self, p)
    }
    fn WriteHeader(&mut self, statusCode: i32) {
        ResponseRecorder::WriteHeader(self, statusCode)
    }
    fn as_flusher(&mut self) -> Option<&mut dyn Flusher> {
        Some(self)
    }
    fn as_hijacker(&mut self) -> Option<&mut dyn Hijacker> {
        Some(self)
    }
    // The recorder wraps the writer of the server: protocol switches (net_http::Upgrade) reach it through here.
    fn Unwrap(&mut self) -> Option<&mut dyn ResponseWriter> {
        Some(&mut *self.ResponseWriter)
    }
    fn trackedHeaderWritten(&self) -> Option<bool> {
        None
    }
    fn HeaderSnapshot(&self) -> Option<nh::Header> {
        self.ResponseWriter.HeaderSnapshot()
    }
}

impl Flusher for ResponseRecorder {
    fn Flush(&mut self) {
        ResponseRecorder::Flush(self)
    }
}

impl Hijacker for ResponseRecorder {
    fn Hijack(&mut self) -> Result<(Box<dyn nh::UpgradedIo>, Vec<u8>)> {
        ResponseRecorder::Hijack(self)
    }
}

impl ReaderFrom for ResponseRecorder {
    fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64> {
        ResponseRecorder::ReadFrom(self, r)
    }
}
