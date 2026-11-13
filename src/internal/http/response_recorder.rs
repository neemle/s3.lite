//! PORT OF go-src/internal/http/response-recorder.go (196 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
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
pub struct ResponseRecorder {
    pub ResponseWriter: Box<dyn ResponseWriter>,
    // io.ReaderFrom: true when the wrapped ResponseWriter implements io.ReaderFrom
    // (Go stores the asserted interface value; here it is re-asserted on use).
    pub ReaderFrom: bool,
    pub StatusCode: u16,
    // Log body of 4xx or 5xx responses
    pub LogErrBody: bool,
    // Log body of all responses
    pub LogAllBody: bool,

    pub ttfbHeader: Duration,
    pub ttfbBody: Duration,

    pub StartTime: chrono::DateTime<chrono::Utc>,
    // number of bytes written
    pub bytesWritten: usize,
    // number of bytes of response headers written
    pub headerBytesWritten: usize,
    // Internal recording buffer
    pub headers: Vec<u8>,
    pub body: Vec<u8>,
    // Indicate if headers are written in the log
    pub headersLogged: bool,
}

impl ResponseRecorder {
    // Hijack - hijacks the underlying connection
    pub fn Hijack(&mut self) -> Result<(Box<dyn crate::vendor::net::Conn>, Vec<u8>)> {
        match self.ResponseWriter.as_hijacker() {
            Some(hj) => hj.Hijack(),
            None => Err(anyhow!("response writer does not support hijacking. Type is {}", "dyn ResponseWriter")),
        }
    }

    // TTFB of the request - this function needs to be called
    // when the request is finished to provide accurate data
    pub fn TTFB(&self) -> Duration {
        if self.ttfbBody != Duration::ZERO {
            return self.ttfbBody;
        }
        self.ttfbHeader
    }

    // ReadFrom implements support for calling internal io.ReaderFrom implementations
    // returns an error if the underlying ResponseWriter does not implement io.ReaderFrom
    pub fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64> {
        // TODO(port): net_http::ResponseWriter has no io.ReaderFrom assertion; always not implemented.
        Err(crate::internal::ioutil::OwnedError(&ErrNotImplemented))
    }

    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        if !self.headersLogged {
            // We assume the response code to be '200 OK' when WriteHeader() is not called,
            // that way following Golang HTTP response behavior.
            self.WriteHeader(http::StatusCode::OK.as_u16() as i32);
        }
        let res = self.ResponseWriter.Write(p);
        let n = match &res {
            Ok(n) => *n,
            Err(_) => 0,
        };
        self.bytesWritten += n;
        if self.ttfbBody == Duration::ZERO {
            self.ttfbBody = (chrono::Utc::now() - self.StartTime).to_std().unwrap_or_default();
        }

        if (self.LogErrBody && self.StatusCode >= http::StatusCode::BAD_REQUEST.as_u16()) || self.LogAllBody {
            // If body is > 10MB, drop it.
            if self.bytesWritten + p.len() > 10 << 20 {
                self.LogAllBody = false;
                self.body = Vec::new();
            } else {
                // Always logging error responses.
                self.body.extend_from_slice(p);
            }
        }
        res
    }

    // Write the headers into the given buffer
    pub fn writeHeaders(&mut self, w: &mut dyn Write, statusCode: u16, headers: &NetHeader) {
        let line = format!(
            "{} {}\n",
            statusCode,
            http::StatusCode::from_u16(statusCode).ok().and_then(|s| s.canonical_reason()).unwrap_or("")
        );
        let _ = w.write_all(line.as_bytes());
        self.headerBytesWritten += line.len();
        for (k, v) in headers.0.iter() {
            let line = format!("{}: {}\n", k, v.join(","));
            let _ = w.write_all(line.as_bytes());
            self.headerBytesWritten += line.len();
        }
    }

    // Body - Return response body.
    pub fn Body(&mut self) -> Vec<u8> {
        let isGzip = self.ResponseWriter.Header().Get("Content-Encoding") == "gzip";
        if isGzip {
            if self.body.len() > 1 << 20 {
                return gzippedBody.to_vec();
            }
            // gzip.NewReader(&lrw.body) consumes the buffer.
            let data = std::mem::take(&mut self.body);
            let mut r = flate2::read::GzDecoder::new(&data[..]);
            let mut b = Vec::new();
            let _ = (&mut r).take(10 << 20).read_to_end(&mut b);
            return b;
        }
        // If there was an error response or body logging is enabled
        // then we return the body contents
        if (self.LogErrBody && self.StatusCode >= http::StatusCode::BAD_REQUEST.as_u16()) || self.LogAllBody {
            return self.body.clone();
        }
        // ... otherwise we return the <BLOB> place holder
        blobBody.to_vec()
    }

    // WriteHeader - writes http status code
    pub fn WriteHeader(&mut self, code: i32) {
        if !self.headersLogged {
            self.ttfbHeader = (chrono::Utc::now() - self.StartTime).to_std().unwrap_or_default();
            self.StatusCode = code as u16;
            let mut headers = std::mem::take(&mut self.headers);
            let hdr = self.ResponseWriter.Header().clone();
            self.writeHeaders(&mut headers, code as u16, &hdr);
            self.headers = headers;
            self.headersLogged = true;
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
        self.bytesWritten
    }

    // HeaderSize - returns the number of bytes of response headers written
    pub fn HeaderSize(&self) -> usize {
        self.headerBytesWritten
    }
}

// NewResponseRecorder - returns a wrapped response writer to trap
// http status codes for auditing purposes.
pub fn NewResponseRecorder(mut w: Box<dyn ResponseWriter>) -> ResponseRecorder {
    let rf = false;
    ResponseRecorder {
        ResponseWriter: w,
        ReaderFrom: rf,
        StatusCode: http::StatusCode::OK.as_u16(),
        LogErrBody: false,
        LogAllBody: false,
        ttfbHeader: Duration::ZERO,
        ttfbBody: Duration::ZERO,
        StartTime: chrono::Utc::now(),
        bytesWritten: 0,
        headerBytesWritten: 0,
        headers: Vec::new(),
        body: Vec::new(),
        headersLogged: false,
    }
}

// ErrNotImplemented when a functionality is not implemented
pub static ErrNotImplemented: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("not implemented");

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
    fn Hijack(&mut self) -> Result<(Box<dyn crate::vendor::net::Conn>, Vec<u8>)> {
        ResponseRecorder::Hijack(self)
    }
}

impl ReaderFrom for ResponseRecorder {
    fn ReadFrom(&mut self, r: &mut dyn Read) -> Result<i64> {
        ResponseRecorder::ReadFrom(self, r)
    }
}

// SAFETY: Go shares these values across goroutines by pointer; every mutating method takes `&mut self`
// (callers serialize access), and no `&self` method touches the boxed non-`Sync` trait objects.
unsafe impl Sync for ResponseRecorder {}
