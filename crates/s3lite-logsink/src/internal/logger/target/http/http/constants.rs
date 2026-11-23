use crate::internal::logger::target::loggertypes as types;
use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use bytes::Bytes;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use std::path::Path;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use crossbeam_channel::{Receiver, Sender, bounded};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use crate::internal::{logger, once, store};
use crate::domain::kernel::roundtrip::{DEFAULT_TRANSPORT, RoundTripper};
use tokio_util::task::TaskTracker;
use crate::internal::logger::target::stored::existing_only;
use crate::internal::logger::target::http::http::queue_worker::QueueWorker;
use crate::internal::logger::target::http::http::log_chan::LogChan;

// Header names of the webhook request (the http crate owns the full header tables; the values are wire contract).
pub(super) const CONTENT_TYPE: &str = "Content-Type";

pub(super) const WEBHOOK_EVENT_PAYLOAD_COUNT: &str = "x-minio-webhook-payload-count";

pub(super) const SRV_VERSION: &str = "x-minio-version";

pub(super) const SRV_DEPLOYMENT_ID: &str = "x-minio-deployment-id";

// maxWorkers is the maximum number of concurrent http loggers
pub(crate) const MAX_WORKERS: i64 = 16;

// maxWorkers is the maximum number of concurrent batch http loggers
pub(crate) const MAX_WORKERS_WITH_BATCH_EVENTS: i64 = 4;

// the suffix for the configured queue dir where the logs will be persisted.
pub const HTTP_LOGGER_EXTENSION: &str = ".http.log";

pub(crate) const STATUS_OFFLINE: i32 = 0;

pub(crate) const STATUS_ONLINE: i32 = 1;

pub(crate) const STATUS_CLOSED: i32 = 2;

pub static LOG_CH_BUFFERS: LazyLock<parking_lot::Mutex<HashMap<String, LogChan>>> = LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

// Lock order: logChLock first, then logChBuffers.
pub(crate) static LOG_CH_LOCK: LazyLock<parking_lot::Mutex<()>> = LazyLock::new(|| parking_lot::Mutex::new(()));
