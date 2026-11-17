//! The legacy `net/http` bridge of the server: a shim `Handler` served as the fallback service of `s3lite-http`.
//!
//! * `bridge`: [`ServerLegacyExt::UseHandler`] and the tower service that runs a shim handler for one request;
//! * `request`: the shim `Request` built from the parts of a hyper request;
//! * `writer`: the shim `ResponseWriter` that streams the handler output to hyper through a bounded channel;
//! * `recorder`: the shim `ResponseWriter` wrapper that records status, sizes and body into `ResponseStats`.
mod bridge;
mod recorder;
mod request;
mod writer;

pub use crate::vendor::net_http::{Flusher, Hijacker, ResponseWriter};
pub use bridge::ServerLegacyExt;
pub use recorder::{NewResponseRecorder, ReaderFrom, RecorderError, ResponseRecorder};

use crate::vendor::net_http as nh;
use s3lite_http::internal::http::NEUTRAL_REQUEST_HEADERS;

// Flush the ResponseWriter.
pub fn Flush(w: &mut dyn ResponseWriter) {
    if let Some(f) = w.as_flusher() {
        f.Flush();
    }
}

/// alias_request_headers copies the value of each neutral request header to its upstream name, which is the one the
/// handlers read; the neutral header stays (a signed request lists it in its SignedHeaders). The neutral spelling wins when a
/// request carries both. (The neutral version over an `http::HeaderMap` is `s3lite_http`'s.)
pub fn alias_request_headers(h: &mut nh::Header) {
    for (neutral, upstream) in NEUTRAL_REQUEST_HEADERS {
        if h.Has(neutral) {
            let v = h.Get(neutral);
            h.Set(upstream, v);
        }
    }
}
