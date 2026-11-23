use s3lite_api::cmd::*;
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, is_form_content_type, sts_form_values};
use s3lite_time::Timestamp;
use std::time::Duration;
use tower::ServiceExt;

pub(super) const FORM: &str = "application/x-www-form-urlencoded";

pub(super) const SIGNED: &str = "AWS4-HMAC-SHA256 Credential=minioadmin/20260101/us-east-1/sts/aws4_request, SignedHeaders=host;x-amz-date, Signature=00";
