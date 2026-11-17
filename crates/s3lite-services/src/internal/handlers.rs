//! Go package `internal/handlers`. Source-address trust and reverse proxying live in crate `s3lite-http` (on an
//! `http::HeaderMap` and the peer facts); this facade re-exports them under the old path and keeps the helpers that
//! read the source address of a shim `net/http` request, for the callers that still hold one.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

use crate::vendor::net_http::Request;
use s3lite_http::internal::handlers as lower;

pub use lower::*;

/// The headers the source-address helpers read, and the Host the request was addressed to, as a neutral view of `r`.
struct SourceView {
    headers: http::HeaderMap,
}

impl SourceView {
    fn of(r: &Request) -> SourceView {
        let mut headers = http::HeaderMap::new();
        let names = [xForwardedFor, xRealIP, forwarded, xForwardedProto, xForwardedScheme, "Host"];
        for name in names {
            let Ok(key) = http::HeaderName::from_bytes(name.as_bytes()) else { continue };
            for v in r.Header.Values(name) {
                if let Ok(value) = http::HeaderValue::from_bytes(&r.Header.WireBytes(&v)) {
                    headers.append(key.clone(), value);
                }
            }
        }
        SourceView { headers }
    }

    fn with<T>(&self, r: &Request, f: impl FnOnce(&SourceReq<'_>) -> T) -> T {
        f(&SourceReq { headers: &self.headers, remote: &r.RemoteAddr, tls: r.TLS.is_some(), host: &r.Host })
    }
}

fn viewed<T>(r: &Request, f: impl FnOnce(&SourceReq<'_>) -> T) -> T {
    SourceView::of(r).with(r, f)
}

/// GetSourceScheme retrieves the scheme from the X-Forwarded-Proto and RFC7239 Forwarded headers (in that order).
pub fn GetSourceScheme(r: &Request) -> String {
    viewed(r, lower::GetSourceScheme)
}

/// GetSourceIPFromHeaders retrieves the client address a request claims to come from, or the empty string when no claim
/// may be believed (see `s3lite_http::internal::handlers::GetSourceIPFromHeaders`).
pub fn GetSourceIPFromHeaders(r: &Request) -> String {
    viewed(r, lower::GetSourceIPFromHeaders)
}

/// TrustsForwardedHeaders reports whether the source-address headers already present on a request may be believed.
pub fn TrustsForwardedHeaders(r: &Request) -> bool {
    viewed(r, lower::TrustsForwardedHeaders)
}

/// GetSourceIPRaw retrieves the IP from the request headers and falls back to r.RemoteAddr when necessary, without
/// bracketing.
pub fn GetSourceIPRaw(r: &Request) -> String {
    viewed(r, lower::GetSourceIPRaw)
}

/// GetSourceIP retrieves the IP from the request headers and falls back to r.RemoteAddr when necessary.
pub fn GetSourceIP(r: &Request) -> String {
    viewed(r, lower::GetSourceIP)
}
