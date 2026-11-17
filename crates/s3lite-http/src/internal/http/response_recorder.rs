//! PORT OF go-src/internal/http/response-recorder.go (196 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::io::{Read, Write};

// ---- Go's net/http interfaces (http.ResponseWriter, http.Flusher, http.Hijacker) live in vendor::net_http ----
pub use crate::vendor::net_http::{ResponseWriter, Flusher, Hijacker};
use crate::vendor::net_http::Header as NetHeader;

// ReaderFrom - stand-in for io.ReaderFrom.
pub trait ReaderFrom {
    fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64>;
}

// ResponseRecorder - is a wrapper to trap the http response
// status code and to record the response body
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

// ResponseStats is the part of a ResponseRecorder that is shared with the trace context.
pub struct ResponseStats {
    pub StartTime: Timestamp,
    st: parking_lot::Mutex<ResponseState>,
}

struct ResponseState {
    StatusCode: u16,
    // Log body of 4xx or 5xx responses
    LogErrBody: bool,
    // Log body of all responses
    LogAllBody: bool,

    ttfbHeader: Duration,
    ttfbBody: Duration,

    // number of bytes written
    bytesWritten: usize,
    // number of bytes of response headers written
    headerBytesWritten: usize,
    // Internal recording buffer
    headers: Vec<u8>,
    body: Vec<u8>,
    // Indicate if headers are written in the log
    headersLogged: bool,
}

impl ResponseStats {
    // recorded is the statistics of a reply that did not go through a recorder (the front service builds its replies as
    // values and knows status, sizes and timings once the body ended).
    pub fn recorded(start: Timestamp, status: u16, ttfb: Duration, headerBytes: usize, bodyBytes: usize) -> ResponseStats {
        ResponseStats {
            StartTime: start,
            st: parking_lot::Mutex::new(ResponseState {
                StatusCode: status,
                LogErrBody: false,
                LogAllBody: false,
                ttfbHeader: ttfb,
                ttfbBody: ttfb,
                bytesWritten: bodyBytes,
                headerBytesWritten: headerBytes,
                headers: Vec::new(),
                body: Vec::new(),
                headersLogged: true,
            }),
        }
    }

    // StatusCode is the status code written so far (200 until WriteHeader).
    pub fn StatusCode(&self) -> u16 {
        self.st.lock().StatusCode
    }

    // SetLogErrBody turns body logging of 4xx or 5xx responses on or off.
    pub fn SetLogErrBody(&self, v: bool) {
        self.st.lock().LogErrBody = v;
    }

    // SetLogAllBody turns body logging of all responses on or off.
    pub fn SetLogAllBody(&self, v: bool) {
        self.st.lock().LogAllBody = v;
    }

    // TTFB of the request - this function needs to be called
    // when the request is finished to provide accurate data
    pub fn TTFB(&self) -> Duration {
        let st = self.st.lock();
        if st.ttfbBody != Duration::ZERO {
            return st.ttfbBody;
        }
        st.ttfbHeader
    }

    // Size - returns  the number of bytes written
    pub fn Size(&self) -> usize {
        self.st.lock().bytesWritten
    }

    // HeaderSize - returns the number of bytes of response headers written
    pub fn HeaderSize(&self) -> usize {
        self.st.lock().headerBytesWritten
    }

    // Body - Return response body. `respHeader` is the header of the response that was written (Go reads it from the
    // wrapped ResponseWriter).
    pub fn Body(&self, respHeader: &NetHeader) -> Vec<u8> {
        let mut st = self.st.lock();
        let isGzip = respHeader.Get("Content-Encoding") == "gzip";
        if isGzip {
            if st.body.len() > 1 << 20 {
                return gzippedBody.to_vec();
            }
            // gzip.NewReader(&lrw.body) consumes the buffer.
            let data = std::mem::take(&mut st.body);
            let mut r = flate2::read::GzDecoder::new(&data[..]);
            let mut b = Vec::new();
            let _ = (&mut r).take(10 << 20).read_to_end(&mut b);
            return b;
        }
        // If there was an error response or body logging is enabled
        // then we return the body contents
        if (st.LogErrBody && st.StatusCode >= http::StatusCode::BAD_REQUEST.as_u16()) || st.LogAllBody {
            return st.body.clone();
        }
        // ... otherwise we return the <BLOB> place holder
        blobBody.to_vec()
    }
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
    pub fn Hijack(&mut self) -> Result<(Box<dyn crate::vendor::net_http::UpgradedIo>, Vec<u8>)> {
        match self.ResponseWriter.as_hijacker() {
            Some(hj) => hj.Hijack(),
            None => Err(anyhow!("response writer does not support hijacking. Type is {}", "dyn ResponseWriter")),
        }
    }

    // TTFB of the request - this function needs to be called
    // when the request is finished to provide accurate data
    pub fn TTFB(&self) -> Duration {
        self.stats.TTFB()
    }

    // ReadFrom implements support for calling internal io.ReaderFrom implementations
    // returns an error if the underlying ResponseWriter does not implement io.ReaderFrom
    pub fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64> {
        // TODO(port): net_http::ResponseWriter has no io.ReaderFrom assertion; always not implemented.
        Err(anyhow::Error::new(RecorderError::NotImplemented))
    }

    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        if !self.stats.st.lock().headersLogged {
            // We assume the response code to be '200 OK' when WriteHeader() is not called,
            // that way following Golang HTTP response behavior.
            self.WriteHeader(http::StatusCode::OK.as_u16() as i32);
        }
        let res = self.ResponseWriter.Write(p);
        let n = match &res {
            Ok(n) => *n,
            Err(_) => 0,
        };
        let mut st = self.stats.st.lock();
        st.bytesWritten += n;
        if st.ttfbBody == Duration::ZERO {
            st.ttfbBody = (Timestamp::now() - self.stats.StartTime).to_std().unwrap_or_default();
        }

        if (st.LogErrBody && st.StatusCode >= http::StatusCode::BAD_REQUEST.as_u16()) || st.LogAllBody {
            // If body is > 10MB, drop it.
            if st.bytesWritten + p.len() > 10 << 20 {
                st.LogAllBody = false;
                st.body = Vec::new();
            } else {
                // Always logging error responses.
                st.body.extend_from_slice(p);
            }
        }
        res
    }

    // Body - Return response body.
    pub fn Body(&mut self) -> Vec<u8> {
        let hdr = self.ResponseWriter.Header().clone();
        self.stats.Body(&hdr)
    }

    // WriteHeader - writes http status code
    pub fn WriteHeader(&mut self, code: i32) {
        if !self.stats.st.lock().headersLogged {
            let hdr = self.ResponseWriter.Header().clone();
            {
                let mut st = self.stats.st.lock();
                st.ttfbHeader = (Timestamp::now() - self.stats.StartTime).to_std().unwrap_or_default();
                st.StatusCode = code as u16;
                let mut headers = std::mem::take(&mut st.headers);
                let hdrBytes = writeHeaders(&mut headers, code as u16, &hdr);
                st.headers = headers;
                st.headerBytesWritten += hdrBytes;
                st.headersLogged = true;
            }
            self.ResponseWriter.WriteHeader(code);
        }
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

// Write the headers into the given buffer, returns the number of bytes written.
fn writeHeaders(w: &mut dyn Write, statusCode: u16, headers: &NetHeader) -> usize {
    let mut n = 0;
    let line = format!(
        "{} {}\n",
        statusCode,
        http::StatusCode::from_u16(statusCode).ok().and_then(|s| s.canonical_reason()).unwrap_or("")
    );
    let _ = w.write_all(line.as_bytes());
    n += line.len();
    for (k, v) in headers.0.iter() {
        let line = format!("{}: {}\n", k, v.join(","));
        let _ = w.write_all(line.as_bytes());
        n += line.len();
    }
    n
}

// NewResponseRecorder - returns a wrapped response writer to trap
// http status codes for auditing purposes.
pub fn NewResponseRecorder(mut w: Box<dyn ResponseWriter>) -> ResponseRecorder {
    let rf = false;
    ResponseRecorder {
        ResponseWriter: w,
        ReaderFrom: rf,
        stats: Arc::new(ResponseStats {
            StartTime: Timestamp::now(),
            st: parking_lot::Mutex::new(ResponseState {
                StatusCode: http::StatusCode::OK.as_u16(),
                LogErrBody: false,
                LogAllBody: false,
                ttfbHeader: Duration::ZERO,
                ttfbBody: Duration::ZERO,
                bytesWritten: 0,
                headerBytesWritten: 0,
                headers: Vec::new(),
                body: Vec::new(),
                headersLogged: false,
            }),
        }),
    }
}

// blobBody returns a dummy body placeholder for blob (binary stream)
pub static blobBody: &[u8] = b"<BLOB>";

// gzippedBody returns a dummy body placeholder for gzipped content
pub static gzippedBody: &[u8] = b"<GZIP>";

impl ResponseWriter for ResponseRecorder {
    fn Header(&mut self) -> &mut NetHeader {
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
    fn HeaderSnapshot(&self) -> Option<NetHeader> {
        self.ResponseWriter.HeaderSnapshot()
    }
}

impl Flusher for ResponseRecorder {
    fn Flush(&mut self) {
        ResponseRecorder::Flush(self)
    }
}

impl Hijacker for ResponseRecorder {
    fn Hijack(&mut self) -> Result<(Box<dyn crate::vendor::net_http::UpgradedIo>, Vec<u8>)> {
        ResponseRecorder::Hijack(self)
    }
}

impl ReaderFrom for ResponseRecorder {
    fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64> {
        ResponseRecorder::ReadFrom(self, r)
    }
}

// Failures of the response recorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RecorderError {
    /// ErrNotImplemented when a functionality is not implemented
    #[error("not implemented")]
    NotImplemented,
}
