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
use s3lite_services::cmd::{canonicalize_e_tag, set_common_headers};
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{ERR_INVALID_PART_NUMBER, ERR_PRECONDITION_FAILED};
use s3s::S3Error;
use std::time::Duration;

/// The error the conditional headers of the request ask for, if any (`None`: the read goes on).
pub(crate) fn verdict(context: &Cx, oi: &ObjectInfo, options: &ObjectOptions) -> Option<S3Error> {
    // A missing or garbage (Unix time 0) modification time disables the conditions.
    if oi.mod_time.is_zero() || oi.mod_time.is_equal(Timestamp::from_secs_nanos(0, 0)) {
        return None;
    }
    if options.part_number > 1 && !oi.parts.iter().any(|part| part.number as i32 == options.part_number) {
        return Some(from_code(ERR_INVALID_PART_NUMBER));
    }
    let region = context.state.cfg.site.read().region();
    not_modified(&context.head.headers, oi, &region).or_else(|| failed(&context.head.headers, oi, &region))
}

fn not_modified(headers: &HeaderMap, oi: &ObjectInfo, region: &str) -> Option<S3Error> {
    let none_match = xhttp::hdr::get(headers, "If-None-Match");
    let since = xhttp::hdr::get(headers, "If-Modified-Since");
    let etag_hit = !none_match.is_empty() && is_etag_equal(&oi.e_tag, &none_match);
    let time_hit = !since.is_empty() && amztime::parse_header(&since).is_ok_and(|time| !modified_since(oi.mod_time, time));
    (etag_hit || time_hit).then(|| with_headers(status_only("NotModified", http::StatusCode::NOT_MODIFIED), oi, region))
}

fn failed(headers: &HeaderMap, oi: &ObjectInfo, region: &str) -> Option<S3Error> {
    let if_match = xhttp::hdr::get(headers, "If-Match");
    let unmodified = xhttp::hdr::get(headers, "If-Unmodified-Since");
    let etag_miss = !if_match.is_empty() && !is_etag_equal(&oi.e_tag, &if_match);
    let time_miss = !unmodified.is_empty()
        && if_match.is_empty()
        && amztime::parse_header(&unmodified).is_ok_and(|time| modified_since(oi.mod_time, time));
    (etag_miss || time_miss).then(|| with_headers(from_code(ERR_PRECONDITION_FAILED), oi, region))
}

/// True when the object was modified after `given` (HTTP dates carry whole seconds, so compare against t + 1s).
fn modified_since(modified: Timestamp, given: Timestamp) -> bool {
    !modified.is_before(given + Duration::from_secs(1))
}

fn is_etag_equal(left: &str, right: &str) -> bool {
    right.trim() == "*" || canonicalize_e_tag(left) == canonicalize_e_tag(right)
}

/// The object headers a 304/412 reply carries.
fn with_headers(mut error: S3Error, oi: &ObjectInfo, region: &str) -> S3Error {
    let mut sink = Sink::default();
    let w = &mut sink.headers;
    set_common_headers(w, region);
    xhttp::hdr::set(w, "Last-Modified", oi.mod_time.to_http_date());
    set_if(w, "ETag", (!oi.e_tag.is_empty()).then(|| format!("\"{}\"", oi.e_tag)));
    set_if(w, "x-amz-version-id", (!oi.version_id.is_empty()).then(|| oi.version_id.clone()));
    set_if(w, "Expires", (!oi.expires.is_zero()).then(|| oi.expires.to_http_date()));
    set_if(w, "Cache-Control", (!oi.cache_control.is_empty()).then(|| oi.cache_control.clone()));
    let mut map = sink.headers;
    map.insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static("application/xml"));
    error.set_headers(map);
    error
}

fn set_if(w: &mut HeaderMap, name: &str, value: Option<String>) {
    if let Some(field_value) = value {
        xhttp::hdr::set(w, name, field_value);
    }
}
