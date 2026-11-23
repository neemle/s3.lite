//! Replies of the REST surfaces.
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::miscutil::unwrap_all;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_services::cmd::{PoolDecommissionControl, TierLookup};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::api_errors::APIError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use axum::body::Body;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use http::StatusCode;

/// A 200 reply without a body.
pub fn empty_reply() -> Response {
    Response::new(Body::empty())
}

/// A 200 reply with the given body (Content-Length is set from it).
pub fn bytes_reply(body: impl Into<Bytes>) -> Response {
    Response::new(Body::from(body.into()))
}

/// The gob encoding of a value: the types peers exchange are plain structs and maps, which always encode.
pub fn gob_bytes<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let mut buffer = Vec::new();
    s3lite_rpc_client::gob::new_encoder(&mut buffer).encode_value(value).expect("a value of a peer reply encodes as gob");
    buffer
}

/// A 200 reply with the gob encoding of `v`.
pub fn gob_reply<T: serde::Serialize>(value: &T) -> Response {
    bytes_reply(gob_bytes(value))
}

fn text_reply(status: StatusCode, text: String) -> Response {
    (status, text).into_response()
}

/// Error of the storage REST endpoints: the status tells the client what happened (412 stale drive, 404 not found,
/// 401 authentication, 499 canceled, 403 everything else) and the body carries the text.
pub struct StorageErr(pub anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for StorageErr {
    fn from(error: E) -> Self {
        StorageErr(error.into())
    }
}

impl StorageErr {
    pub fn status(&self) -> StatusCode {
        use super::super::{AuthTokenError, StorageError};
        let error = unwrap_all(&self.0);
        let es = error.to_string();
        let is = |displayed: &dyn std::fmt::Display| es == displayed.to_string();
        if is(&StorageError::DiskStale) {
            StatusCode::PRECONDITION_FAILED
        } else if is(&StorageError::FileNotFound) || is(&StorageError::FileVersionNotFound) {
            StatusCode::NOT_FOUND
        } else if [AuthTokenError::InvalidAccessKeyID, AuthTokenError::AccessKeyDisabled, AuthTokenError::NoAuthToken, AuthTokenError::MalformedAuth, AuthTokenError::Authentication, AuthTokenError::SkewedAuthTime].iter().any(|error| is(error)) {
            StatusCode::UNAUTHORIZED
        } else if es == "context canceled" || es == "context deadline exceeded" {
            StatusCode::from_u16(499).unwrap_or(StatusCode::FORBIDDEN)
        } else {
            StatusCode::FORBIDDEN
        }
    }
}

impl IntoResponse for StorageErr {
    fn into_response(self) -> Response {
        let status = self.status();
        text_reply(status, unwrap_all(&self.0).to_string())
    }
}

/// Error of the peer REST endpoints: always 403 with the text.
pub struct PeerErr(pub anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for PeerErr {
    fn from(error: E) -> Self {
        PeerErr(error.into())
    }
}

impl IntoResponse for PeerErr {
    fn into_response(self) -> Response {
        text_reply(StatusCode::FORBIDDEN, self.0.to_string())
    }
}

/// A reply with the given status and no body.
pub fn status_reply(status: u16) -> Response {
    StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR).into_response()
}

/// Sets a header of a reply (an invalid name or value is skipped).
pub fn set_header(resp: &mut Response, name: &str, value: &str) {
    if let (Ok(header_name), Ok(header_value)) = (http::HeaderName::from_bytes(name.as_bytes()), http::HeaderValue::from_str(value)) {
        resp.headers_mut().insert(header_name, header_value);
    }
}

/// The error reply of the non-S3 endpoints: the status of the error and the body `{"error":"<message>"}`. The S3 endpoints
/// answer in XML, administration does not.
pub fn json_error(_ctx: &s3lite_ctx::Ctx, error: APIError, _resource: &str) -> Response {
    let status = u16::try_from(error.http_status_code).ok().filter(|status| (100..=999).contains(status)).unwrap_or(500);
    let retry = status == 503 || status == 429;
    let body = serde_json::json!({ "error": error.description }).to_string();
    let mut resp = (StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), body).into_response();
    set_header(&mut resp, "content-type", "application/json");
    if retry {
        // user-agents retry after 60 seconds
        set_header(&mut resp, "retry-after", "60");
    }
    resp
}
