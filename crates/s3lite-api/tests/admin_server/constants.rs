use s3lite_api::cmd::*;
use axum::body::Body;
use bytes::Bytes;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, Frame, RestReq, StreamKind, chunk_frames, json_line, stream_reply};
use s3lite_api::admin_types;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;

pub(super) const API_ROOT: &str = "/api/v1";

/// Every route of the family with a request that matches it.
pub(super) const ROUTES: &[(&str, &str)] = &[
    ("GET", "/info"),
    ("GET", "/storage"),
    ("GET", "/usage?capacity=true"),
    ("GET", "/metrics?n=1"),
    ("GET", "/health-info"),
    ("POST", "/service/restart"),
    ("POST", "/update?updateURL=http%3A%2F%2Fhost%2Frelease"),
    ("POST", "/heal"),
    ("POST", "/heal/bucket"),
    ("POST", "/heal/bucket/some/prefix"),
    ("GET", "/heal-status"),
    ("GET", "/locks"),
    ("DELETE", "/locks?paths=bucket%2Fobject"),
    ("POST", "/speedtest/object"),
    ("POST", "/speedtest/drive"),
    ("POST", "/speedtest/net"),
    ("POST", "/speedtest/site"),
    ("GET", "/trace"),
    ("GET", "/log"),
];
