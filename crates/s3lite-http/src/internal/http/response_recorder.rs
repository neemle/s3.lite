//! PORT OF go-src/internal/http/response-recorder.go (196 lines): the statistics half. The wrapper that records what a
//! `net/http` `ResponseWriter` is given lives with the legacy bridge of `s3lite-services` and reports into
//! [`ResponseStats`] through `note_header` / `note_write`.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::io::{Read, Write};

// ResponseStats - status, sizes, timings and (optionally) the body of a response, shared with the trace context. The
// writer that records into it (Go's ResponseRecorder) shares it through `Arc`; everything is behind its own lock, which is
// never held across a call into a writer.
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
    pub fn Body(&self, respHeader: &http::HeaderMap) -> Vec<u8> {
        let mut st = self.st.lock();
        let isGzip = respHeader.get(http::header::CONTENT_ENCODING).is_some_and(|v| v.as_bytes() == b"gzip");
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

impl ResponseStats {
    // new - the statistics of a response that has not started.
    pub fn new() -> ResponseStats {
        ResponseStats {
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
        }
    }

    // headers_logged - was the status written (explicitly, or by the first body write)?
    pub fn headers_logged(&self) -> bool {
        self.st.lock().headersLogged
    }

    // note_header - the writer was given its status and header (`fields` are the names with their values joined by
    // commas). Only the first call counts, as only the first WriteHeader goes out.
    pub fn note_header<'a>(&self, code: u16, fields: impl IntoIterator<Item = (&'a str, String)>) {
        let mut st = self.st.lock();
        if st.headersLogged {
            return;
        }
        st.ttfbHeader = (Timestamp::now() - self.StartTime).to_std().unwrap_or_default();
        st.StatusCode = code;
        let mut headers = std::mem::take(&mut st.headers);
        let n = writeHeaders(&mut headers, code, fields);
        st.headers = headers;
        st.headerBytesWritten += n;
        st.headersLogged = true;
    }

    // note_write - the writer was given `p` and accepted `n` bytes of it.
    pub fn note_write(&self, p: &[u8], n: usize) {
        let mut st = self.st.lock();
        st.bytesWritten += n;
        if st.ttfbBody == Duration::ZERO {
            st.ttfbBody = (Timestamp::now() - self.StartTime).to_std().unwrap_or_default();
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
    }
}

impl Default for ResponseStats {
    fn default() -> ResponseStats {
        ResponseStats::new()
    }
}

// Write the headers into the given buffer, returns the number of bytes written.
fn writeHeaders<'a>(w: &mut dyn Write, statusCode: u16, fields: impl IntoIterator<Item = (&'a str, String)>) -> usize {
    let mut n = 0;
    let line = format!(
        "{} {}\n",
        statusCode,
        http::StatusCode::from_u16(statusCode).ok().and_then(|s| s.canonical_reason()).unwrap_or("")
    );
    let _ = w.write_all(line.as_bytes());
    n += line.len();
    for (k, v) in fields {
        let line = format!("{}: {}\n", k, v);
        let _ = w.write_all(line.as_bytes());
        n += line.len();
    }
    n
}

// blobBody returns a dummy body placeholder for blob (binary stream)
pub static blobBody: &[u8] = b"<BLOB>";

// gzippedBody returns a dummy body placeholder for gzipped content
pub static gzippedBody: &[u8] = b"<GZIP>";
