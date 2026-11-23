//! AWS Signature V4 / V2 request signing for the requests of the tests, written against the wire format and not shared with
//! the server (the server verifies with the s3s crates).
//!
//! Hand written, operating on a small [`SignRequest`] description (method, url pieces and
//! headers) instead of `*http.Request`.

#![warn(unused_must_use)]

mod constants;
mod sign_request;
mod sign_v2;
mod signing_scope;
mod sign_params;
mod streaming_chunker;

pub use constants::{EMPTY_SHA256, SIGN_V4_ALGORITHM};
pub(crate) use constants::{
    ISO8601_DATE_FORMAT, STREAMING_PAYLOAD_HDR, STREAMING_SIGN_ALGORITHM, UNSIGNED_PAYLOAD,
    YYYYMMDD,
};
pub use sign_request::SignRequest;
pub use sign_v2::{sign_v4_with, sum256};
pub(crate) use sign_v2::{
    canonical_query, encode_path, encode_query_value, pre_sign_v2, pre_sign_v4, sign_v2,
    streaming_sign_v4, sum_hmac,
};
pub(crate) use signing_scope::SigningScope;
pub use sign_params::SignParams;
pub(crate) use streaming_chunker::StreamingChunker;

use constants::{SIGN_V2_ALGORITHM};
use sign_v2::{canonical_request};
