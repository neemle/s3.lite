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

/// A value that cannot be encoded as JSON.
pub(super) struct Unencodable;

impl serde::Serialize for Unencodable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("this value has no JSON form"))
    }
}
