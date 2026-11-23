use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::handler::Handler;

/// Method suffix, the query keys the call requires, trace name and handler of every HTTP call.
pub(super) const ROUTES: [(&str, &[&str], &str, Handler); 8] = [
    (PEER_REST_METHOD_HEALTH, &[], "peer.Health", |server, request| server.health(request).boxed()),
    (PEER_REST_METHOD_VERIFY_BINARY, &[PEER_RESTURL, PEER_REST_SHA256_SUM, PEER_REST_RELEASE_INFO], "peer.VerifyBinary", |server, request| server.in_place_update(request).boxed()),
    (PEER_REST_METHOD_COMMIT_BINARY, &[], "peer.CommitBinary", |server, request| server.in_place_update(request).boxed()),
    (PEER_REST_METHOD_GET_REPLICATION_MRF, &[PEER_REST_BUCKET], "peer.GetReplicationMRF", |server, request| server.get_replication_mrf(request).boxed()),
    (PEER_REST_METHOD_SPEED_TEST, &[], "peer.SpeedTest", |server, request| server.speed_test(request).boxed()),
    (PEER_REST_METHOD_DRIVE_SPEED_TEST, &[], "peer.DriveSpeedTest", |server, request| server.drive_speed_test(request).boxed()),
    (PEER_REST_METHOD_NETPERF, &[], "peer.Netperf", |server, request| server.net_speed_test(request).boxed()),
    (PEER_REST_METHOD_DEV_NULL, &[], "peer.DevNull", |server, request| server.dev_null(request).boxed()),
];
