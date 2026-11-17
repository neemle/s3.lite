//! Replies of the REST surfaces.
use super::super::*;
use axum::body::Body;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use http::StatusCode;

/// A 200 reply without a body.
pub fn empty_reply() -> Response {
    Response::new(Body::empty())
}

/// A 200 reply with the given body (Content-Length is set from it).
pub fn bytes_reply(b: impl Into<Bytes>) -> Response {
    Response::new(Body::from(b.into()))
}

/// A 200 reply with the gob encoding of `v`.
pub fn gob_reply<T: serde::Serialize>(v: &T) -> Result<Response, PeerErr> {
    let mut buf = Vec::new();
    s3lite_rpc_client::gob::NewEncoder(&mut buf).Encode(v)?;
    Ok(bytes_reply(buf))
}

fn text_reply(status: StatusCode, text: String) -> Response {
    (status, text).into_response()
}

/// Error of the storage REST endpoints: the status tells the client what happened (412 stale drive, 404 not found,
/// 401 authentication, 499 canceled, 403 everything else) and the body carries the text.
pub struct StorageErr(pub anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for StorageErr {
    fn from(e: E) -> Self {
        StorageErr(e.into())
    }
}

impl StorageErr {
    pub fn status(&self) -> StatusCode {
        use super::super::{AuthTokenError as A, StorageError as S};
        let err = unwrapAll(&self.0);
        let es = err.to_string();
        let is = |e: &dyn std::fmt::Display| es == e.to_string();
        if is(&S::DiskStale) {
            StatusCode::PRECONDITION_FAILED
        } else if is(&S::FileNotFound) || is(&S::FileVersionNotFound) {
            StatusCode::NOT_FOUND
        } else if [A::InvalidAccessKeyID, A::AccessKeyDisabled, A::NoAuthToken, A::MalformedAuth, A::Authentication, A::SkewedAuthTime].iter().any(|e| is(e)) {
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
        text_reply(status, unwrapAll(&self.0).to_string())
    }
}

/// Error of the peer REST endpoints: always 403 with the text.
pub struct PeerErr(pub anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for PeerErr {
    fn from(e: E) -> Self {
        PeerErr(e.into())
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
    if let (Ok(n), Ok(v)) = (http::HeaderName::from_bytes(name.as_bytes()), http::HeaderValue::from_str(value)) {
        resp.headers_mut().insert(n, v);
    }
}

/// The error reply of the non-S3 endpoints: the status of the error and its JSON description (`Code`, `Message`,
/// `Resource`, ...). The S3 endpoints answer in XML, administration does not.
pub fn json_error(ctx: &s3lite_ctx::Ctx, err: APIError, resource: &str) -> Response {
    let status = u16::try_from(err.HTTPStatusCode).ok().filter(|s| (100..=999).contains(s)).unwrap_or(500);
    let retry = status == 503 || status == 429;
    let body = encodeResponseJSON(&getAPIErrorResponse(ctx, err, resource, "", &globalDeploymentID()));
    let mut resp = (StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), body).into_response();
    set_header(&mut resp, "content-type", "application/json");
    if retry {
        // user-agents retry after 60 seconds
        set_header(&mut resp, "retry-after", "60");
    }
    resp
}
