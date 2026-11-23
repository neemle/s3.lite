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
use crate::cmd::storage_rest_server::storage_rest_server::StorageRESTServer;

/// The drives of this node by their path prefix.
pub(crate) struct StorageHttp {
    pub servers: HashMap<String, Arc<StorageRESTServer>>,
}

impl StorageHttp {
/// The drive and the call a path names: `<prefix>/<drive path>/v63/<method>`.
    pub(super) fn resolve(&self, path: &str) -> Option<(&Arc<StorageRESTServer>, String)> {
        self.servers.iter().find_map(|(drive, server)| {
            let call = path.strip_prefix(drive.as_str())?.strip_prefix(&format!("/{STORAGE_REST_VERSION}"))?;
            Some((server, call.to_string()))
        })
    }
}
