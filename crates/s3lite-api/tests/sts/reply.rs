use s3lite_api::cmd::*;
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, is_form_content_type, sts_form_values};
use s3lite_time::Timestamp;
use std::time::Duration;
use tower::ServiceExt;

/// What a request got: status, headers and body text.
pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) headers: http::HeaderMap,
    pub(super) body: String,
}

impl Reply {
pub(super) fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|headers| headers.to_str().ok()).unwrap_or_default()
    }

/// The reply is an STS error in the AWS XML format with the status, the code and (a part of) the message.
    pub(super) fn assert_sts_error(&self, status: u16, code: &str, message: &str) {
        assert_eq!(self.status, status, "{}", self.body);
        assert_eq!(self.header("content-type"), "application/xml", "{}", self.body);
        assert!(self.body.starts_with("<?xml"), "{}", self.body);
        assert!(self.body.contains("<ErrorResponse"), "{}", self.body);
        assert!(self.body.contains(&format!("<Code>{code}</Code>")), "{}", self.body);
        assert!(self.body.contains("<Message>") && self.body.contains(message), "{}", self.body);
        assert!(self.body.contains("<RequestId>"), "{}", self.body);
        assert!(!self.header("x-amz-request-id").is_empty(), "the standard headers are on the reply");
    }
}
