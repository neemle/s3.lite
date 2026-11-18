//! PORT OF go-src/internal/http/response-recorder.go (196 lines): the statistics half; a response writer reports into
//! [`ResponseStats`] through `note_header` / `note_write`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use std::io::{Read, Write};

// ResponseStats - status, sizes, timings and (optionally) the body of a response, shared with the trace context. The
// writer that records into it (Go's ResponseRecorder) shares it through `Arc`; everything is behind its own lock, which is
// never held across a call into a writer.
pub struct ResponseStats {
    pub start_time: Timestamp,
    st: parking_lot::Mutex<ResponseState>,
}

struct ResponseState {
    status_code: u16,
    // Log body of 4xx or 5xx responses
    log_err_body: bool,
    // Log body of all responses
    log_all_body: bool,

    ttfb_header: Duration,
    ttfb_body: Duration,

    // number of bytes written
    bytes_written: usize,
    // number of bytes of response headers written
    header_bytes_written: usize,
    // Internal recording buffer
    headers: Vec<u8>,
    body: Vec<u8>,
    // Indicate if headers are written in the log
    headers_logged: bool,
}

impl ResponseStats {
    // recorded is the statistics of a reply that did not go through a recorder (the front service builds its replies as
    // values and knows status, sizes and timings once the body ended).
    pub fn recorded(start: Timestamp, status: u16, ttfb: Duration, header_bytes: usize, body_bytes: usize) -> ResponseStats {
        ResponseStats {
            start_time: start,
            st: parking_lot::Mutex::new(ResponseState {
                status_code: status,
                log_err_body: false,
                log_all_body: false,
                ttfb_header: ttfb,
                ttfb_body: ttfb,
                bytes_written: body_bytes,
                header_bytes_written: header_bytes,
                headers: Vec::new(),
                body: Vec::new(),
                headers_logged: true,
            }),
        }
    }

    // StatusCode is the status code written so far (200 until WriteHeader).
    pub fn status_code(&self) -> u16 {
        self.st.lock().status_code
    }

    // SetLogErrBody turns body logging of 4xx or 5xx responses on or off.
    pub fn set_log_err_body(&self, enabled: bool) {
        self.st.lock().log_err_body = enabled;
    }

    // SetLogAllBody turns body logging of all responses on or off.
    pub fn set_log_all_body(&self, enabled: bool) {
        self.st.lock().log_all_body = enabled;
    }

    // TTFB of the request - this function needs to be called
    // when the request is finished to provide accurate data
    pub fn ttfb(&self) -> Duration {
        let state = self.st.lock();
        if state.ttfb_body != Duration::ZERO {
            return state.ttfb_body;
        }
        state.ttfb_header
    }

    // Size - returns  the number of bytes written
    pub fn size(&self) -> usize {
        self.st.lock().bytes_written
    }

    // HeaderSize - returns the number of bytes of response headers written
    pub fn header_size(&self) -> usize {
        self.st.lock().header_bytes_written
    }

    // Body - Return response body. `respHeader` is the header of the response that was written (Go reads it from the
    // wrapped ResponseWriter).
    pub fn body(&self, resp_header: &http::HeaderMap) -> Vec<u8> {
        let mut state = self.st.lock();
        let is_gzip = resp_header.get(http::header::CONTENT_ENCODING).is_some_and(|header_value| header_value.as_bytes() == b"gzip");
        if is_gzip {
            if state.body.len() > 1 << 20 {
                return GZIPPED_BODY.to_vec();
            }
            // gzip.NewReader(&lrw.body) consumes the buffer.
            let data = std::mem::take(&mut state.body);
            let mut decoder = flate2::read::GzDecoder::new(&data[..]);
            let mut decoded = Vec::new();
            let _ = (&mut decoder).take(10 << 20).read_to_end(&mut decoded);
            return decoded;
        }
        // If there was an error response or body logging is enabled
        // then we return the body contents
        if (state.log_err_body && state.status_code >= http::StatusCode::BAD_REQUEST.as_u16()) || state.log_all_body {
            return state.body.clone();
        }
        // ... otherwise we return the <BLOB> place holder
        BLOB_BODY.to_vec()
    }
}

impl ResponseStats {
    // new - the statistics of a response that has not started.
    pub fn new() -> ResponseStats {
        ResponseStats {
            start_time: Timestamp::now(),
            st: parking_lot::Mutex::new(ResponseState {
                status_code: http::StatusCode::OK.as_u16(),
                log_err_body: false,
                log_all_body: false,
                ttfb_header: Duration::ZERO,
                ttfb_body: Duration::ZERO,
                bytes_written: 0,
                header_bytes_written: 0,
                headers: Vec::new(),
                body: Vec::new(),
                headers_logged: false,
            }),
        }
    }

    // headers_logged - was the status written (explicitly, or by the first body write)?
    pub fn headers_logged(&self) -> bool {
        self.st.lock().headers_logged
    }

    // note_header - the writer was given its status and header (`fields` are the names with their values joined by
    // commas). Only the first call counts, as only the first WriteHeader goes out.
    pub fn note_header<'a>(&self, code: u16, fields: impl IntoIterator<Item = (&'a str, String)>) {
        let mut state = self.st.lock();
        if state.headers_logged {
            return;
        }
        state.ttfb_header = (Timestamp::now() - self.start_time).to_std().unwrap_or_default();
        state.status_code = code;
        let mut headers = std::mem::take(&mut state.headers);
        let n = write_headers(&mut headers, code, fields);
        state.headers = headers;
        state.header_bytes_written += n;
        state.headers_logged = true;
    }

    // note_write - the writer was given `p` and accepted `n` bytes of it.
    pub fn note_write(&self, chunk: &[u8], n: usize) {
        let mut state = self.st.lock();
        state.bytes_written += n;
        if state.ttfb_body == Duration::ZERO {
            state.ttfb_body = (Timestamp::now() - self.start_time).to_std().unwrap_or_default();
        }
        if (state.log_err_body && state.status_code >= http::StatusCode::BAD_REQUEST.as_u16()) || state.log_all_body {
            // If body is > 10MB, drop it.
            if state.bytes_written + chunk.len() > 10 << 20 {
                state.log_all_body = false;
                state.body = Vec::new();
            } else {
                // Always logging error responses.
                state.body.extend_from_slice(chunk);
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
fn write_headers<'a>(w: &mut dyn Write, status_code: u16, fields: impl IntoIterator<Item = (&'a str, String)>) -> usize {
    let mut n = 0;
    let line = format!(
        "{} {}\n",
        status_code,
        http::StatusCode::from_u16(status_code).ok().and_then(|status| status.canonical_reason()).unwrap_or("")
    );
    let _ = w.write_all(line.as_bytes());
    n += line.len();
    for (k, value) in fields {
        let line = format!("{}: {}\n", k, value);
        let _ = w.write_all(line.as_bytes());
        n += line.len();
    }
    n
}

// blobBody returns a dummy body placeholder for blob (binary stream)
pub static BLOB_BODY: &[u8] = b"<BLOB>";

// gzippedBody returns a dummy body placeholder for gzipped content
pub static GZIPPED_BODY: &[u8] = b"<GZIP>";
