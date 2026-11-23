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

// Converts the response shape of the async storage handlers into the grid response type.
pub trait GridResp<Resp> {
    fn into_grid_resp(self) -> Resp;
}

impl GridResp<grid::NoPayload> for grid::NoPayload {
    fn into_grid_resp(self) -> grid::NoPayload {
        self
    }
}

impl<R: Default> GridResp<R> for Option<Box<R>> {
    fn into_grid_resp(self) -> R {
        self.map(|boxed| *boxed).unwrap_or_default()
    }
}
