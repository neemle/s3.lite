//! Request machinery of the S3 client: URL building, signing, sending, retry timer,
//! error response decoding and bucket location (region) discovery.
//!
//! Mirrors `api.go` (`newRequest`, `executeMethod`, `makeTargetURL`), `retry.go`,
//! `api-error-response.go` and `bucket-cache.go` of S3 client v7.

#![warn(unused_must_use)]

mod constants;
mod http_err;
mod parse_header;
mod signing;
mod client_inner;
mod client_inner_execute_learned;
mod buffered;
mod attempt;
mod pump_job;
mod body_chunk;
mod pump;
mod sync_stream;
mod req_meta;

pub(super) use http_err::{check_bucket, check_object, err_invalid_argument, err_invalid_object_name, err_unexpected_eof, header_str, new_http_client, new_http_client_with_timeout, percent_decode, resp_to_error, trim_etag};
#[cfg(test)]
pub(super) use http_err::{err_invalid_bucket_name, is_http_status_retryable, is_request_error_retryable, is_s3_code_retryable, retry_sleep};
pub(super) use parse_header::{expiry_date_of, format_rfc3339_nano, wire_time0, header_map_of, parse_http_time, parse_iso_time, read_some, to_object_info};
#[cfg(test)]
pub(super) use parse_header::canonical_header_key;
#[cfg(test)]
pub(super) use signing::Signing;
pub(super) use client_inner::ClientInner;
pub(super) use req_meta::ReqMeta;

