//! The conditional request headers of GET and HEAD: If-None-Match and If-Modified-Since answer 304, If-Match and
//! If-Unmodified-Since answer 412, a part number beyond the stored parts answers InvalidPartNumber. The verdict is an
//! error that carries the object headers of the reply (the old `writeHeadersPrecondition`).
use crate::ctx::Cx;
use crate::errors::{from_code, status_only};
use crate::reply::Sink;
use http::HeaderMap;
use s3lite_services::internal::http as xhttp;
use s3lite_services::internal::amztime;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{canonicalizeETag, setCommonHeaders};
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ErrInvalidPartNumber, ErrPreconditionFailed};
use s3s::S3Error;
use std::time::Duration;

/// The error the conditional headers of the request ask for, if any (`None`: the read goes on).
pub(crate) fn verdict(cx: &Cx, oi: &ObjectInfo, opts: &ObjectOptions) -> Option<S3Error> {
    // A missing or garbage (Unix time 0) modification time disables the conditions.
    if oi.ModTime.is_zero() || oi.ModTime.is_equal(Timestamp::from_secs_nanos(0, 0)) {
        return None;
    }
    if opts.PartNumber > 1 && !oi.Parts.iter().any(|p| p.Number as i32 == opts.PartNumber) {
        return Some(from_code(ErrInvalidPartNumber));
    }
    let region = cx.state.cfg.site.read().Region();
    not_modified(&cx.head.headers, oi, &region).or_else(|| failed(&cx.head.headers, oi, &region))
}

fn not_modified(h: &HeaderMap, oi: &ObjectInfo, region: &str) -> Option<S3Error> {
    let none_match = xhttp::hdr::get(h, "If-None-Match");
    let since = xhttp::hdr::get(h, "If-Modified-Since");
    let etag_hit = !none_match.is_empty() && is_etag_equal(&oi.ETag, &none_match);
    let time_hit = !since.is_empty() && amztime::ParseHeader(&since).is_ok_and(|t| !modified_since(oi.ModTime, t));
    (etag_hit || time_hit).then(|| with_headers(status_only("NotModified", http::StatusCode::NOT_MODIFIED), oi, region))
}

fn failed(h: &HeaderMap, oi: &ObjectInfo, region: &str) -> Option<S3Error> {
    let if_match = xhttp::hdr::get(h, "If-Match");
    let unmodified = xhttp::hdr::get(h, "If-Unmodified-Since");
    let etag_miss = !if_match.is_empty() && !is_etag_equal(&oi.ETag, &if_match);
    let time_miss = !unmodified.is_empty()
        && if_match.is_empty()
        && amztime::ParseHeader(&unmodified).is_ok_and(|t| modified_since(oi.ModTime, t));
    (etag_miss || time_miss).then(|| with_headers(from_code(ErrPreconditionFailed), oi, region))
}

/// True when the object was modified after `given` (HTTP dates carry whole seconds, so compare against t + 1s).
fn modified_since(modified: Timestamp, given: Timestamp) -> bool {
    !modified.is_before(given + Duration::from_secs(1))
}

fn is_etag_equal(left: &str, right: &str) -> bool {
    right.trim() == "*" || canonicalizeETag(left) == canonicalizeETag(right)
}

/// The object headers a 304/412 reply carries.
fn with_headers(mut err: S3Error, oi: &ObjectInfo, region: &str) -> S3Error {
    let mut sink = Sink::default();
    let w = &mut sink.headers;
    setCommonHeaders(w, region);
    xhttp::hdr::set(w, "Last-Modified", oi.ModTime.to_http_date());
    set_if(w, "ETag", (!oi.ETag.is_empty()).then(|| format!("\"{}\"", oi.ETag)));
    set_if(w, "x-amz-version-id", (!oi.VersionID.is_empty()).then(|| oi.VersionID.clone()));
    set_if(w, "Expires", (!oi.Expires.is_zero()).then(|| oi.Expires.to_http_date()));
    set_if(w, "Cache-Control", (!oi.CacheControl.is_empty()).then(|| oi.CacheControl.clone()));
    let mut map = sink.headers;
    map.insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("application/xml"));
    err.set_headers(map);
    err
}

fn set_if(w: &mut HeaderMap, name: &str, value: Option<String>) {
    if let Some(v) = value {
        xhttp::hdr::set(w, name, v);
    }
}
