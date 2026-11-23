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

/// What a drive error is when it is reported at start-up.
pub(super) enum DriveFault {
    XlBackend,
    UnsupportedDisk,
    DiskNotDir,
    DiskAccessDenied,
    FaultyDisk,
    DiskFull,
    InconsistentDisk,
    Unexpected,
}

impl DriveFault {
pub(super) fn of(error: &anyhow::Error) -> DriveFault {
        let kinds = [
            (StorageError::XLBackend, DriveFault::XlBackend),
            (StorageError::UnsupportedDisk, DriveFault::UnsupportedDisk),
            (StorageError::DiskNotDir, DriveFault::DiskNotDir),
            (StorageError::DiskAccessDenied, DriveFault::DiskAccessDenied),
            (StorageError::FaultyDisk, DriveFault::FaultyDisk),
            (StorageError::DiskFull, DriveFault::DiskFull),
            (StorageError::InconsistentDisk, DriveFault::InconsistentDisk),
        ];
        kinds.into_iter().find(|(kind, _)| storage_errors_is(error, kind)).map_or(DriveFault::Unexpected, |(_, fault)| fault)
    }
}
