//! What is left of the legacy `net/http` bridge: the shim `ResponseWriter` helpers of the S3 pipeline and the neutral
//! request-header aliasing over a shim header. They go with the net/http shim.
use crate::vendor::net_http as nh;
use s3lite_http::internal::http::NEUTRAL_REQUEST_HEADERS;

pub use crate::vendor::net_http::{Flusher, Hijacker, ResponseWriter};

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
