use crate::cmd::*;
use crate::cmd::tests::faulty_objects::FaultyObjects;
use crate::cmd::tests::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::rest_kit::{AdminCall, RestReq};
use axum::body::Body;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Req, Resp};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(super) const VERSIONING_ENABLED: &str = r#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>"#;

pub(super) const ACCESS_DENIED: &str = r#"<Error><Code>AccessDenied</Code><Message>Access Denied.</Message><RequestId>1</RequestId></Error>"#;
