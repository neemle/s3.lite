use crate::cmd::*;
use crate::cmd::tests::server::TestServer;
use crate::cmd::rest_kit::routes::{Claim, RouteReq, RouteTable};
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::{
    AdminCall, Frame, RestReq, StreamKind, StreamOut, json_line, keepalive_response, ok_json_line,
    pump, stream_reply,
};
use crate::pkg::policy;
use anyhow::anyhow;
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use futures::FutureExt;
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

/// A body that cannot be encoded as JSON.
pub(super) struct Unencodable;

impl serde::Serialize for Unencodable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("this value has no JSON form"))
    }
}
