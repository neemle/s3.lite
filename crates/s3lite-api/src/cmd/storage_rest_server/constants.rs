use crate::cmd::*;
use crate::prelude::*;
use crate::internal::jwt as xjwt;
use crate::pkg::net as xnet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::internal::{config, grid, logger};
use crate::admin_types;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio_util::sync::CancellationToken;
use std::collections::HashMap;
use futures::future::{BoxFuture, FutureExt};
use crate::cmd::rest_kit::{RestReq, StorageErr, bytes_reply, empty_reply, keepalive_response, named};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use futures::TryStreamExt;
use http::{Method, StatusCode};
use crate::cmd::storage_rest_server::handler::Handler;

// TODO(port): net/http, mux, golang-jwt request extractor -> placeholders






// maxAppendFilePrealloc bounds how much AppendFileHandler reserves up front
// from the caller-declared Content-Length. It only affects pre-reservation:
// bodies larger than this are still read in full, they just grow into place.
//
// Kept small deliberately. The reservation happens before a single body byte
// arrives, so whatever it is, an attacker gets it for free on every concurrent
// request - a large bound simply moves the exhaustion threshold rather than
// removing it. 1 MiB matches the common erasure block size, so the ordinary
// append still completes in one allocation.
pub(crate) const MAX_APPEND_FILE_PREALLOC: i64 = 1 << 20;

// maxReadFileLength caps ReadFileHandler's buffer. ReadFile serves the legacy
// whole-file bitrot reader, whose length is ShardFileOffset over a single part,
// and an S3 part is at most 5 GiB -- so no legitimate call can ask for more.
pub const MAX_READ_FILE_LENGTH: i64 = 5 << 30;

// DefaultSkewTime - skew time is 15 minutes between s3.lite peers.
pub(crate) const DEFAULT_SKEW_TIME: Duration = Duration::from_secs(15 * 60);

/// The most a request body that carries metadata (versions, paths) may have.
pub(super) const MAX_META_BODY: usize = 256 << 20;

/// Method, path suffix, trace name and handler of every HTTP call.
pub(super) const ROUTES: [(Method, &str, &str, Handler); 13] = [
    (Method::POST, STORAGE_REST_METHOD_HEALTH, "storageR.Health", |server, request| server.health(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_APPEND_FILE, "storageR.AppendFile", |server, request| server.append_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_CREATE_FILE, "storageR.CreateFile", |server, request| server.create_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_DELETE_VERSIONS, "storageR.DeleteVersions", |server, request| server.delete_versions(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_VERIFY_FILE, "storageR.VerifyFile", |server, request| server.verify_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_STAT_INFO_FILE, "storageR.StatInfoFile", |server, request| server.stat_info_file(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_CLEAN_ABANDONED, "storageR.CleanAbandonedData", |server, request| server.clean_abandoned(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_DELETE_BULK, "storageR.DeleteBulk", |server, request| server.delete_bulk(request).boxed()),
    (Method::POST, STORAGE_REST_METHOD_READ_PARTS, "storageR.ReadParts", |server, request| server.read_parts(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_FILE_STREAM, "storageR.ReadFileStream", |server, request| server.read_file_stream(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_VERSION, "storageR.ReadVersion", |server, request| server.read_version(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_XL, "storageR.ReadXL", |server, request| server.read_xl(request).boxed()),
    (Method::GET, STORAGE_REST_METHOD_READ_FILE, "storageR.ReadFile", |server, request| server.read_file(request).boxed()),
];
