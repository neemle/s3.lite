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
use crate::internal::logger::target::http::http::log_once_fn::LogOnceFn;

// Config http logger target
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "userAgent")]
    pub user_agent: String,
    #[serde(rename = "endpoint")]
    pub endpoint: Option<xnet::URL>,
    #[serde(rename = "authToken")]
    pub auth_token: String,
    #[serde(rename = "clientCert")]
    pub client_cert: String,
    #[serde(rename = "clientKey")]
    pub client_key: String,
    #[serde(rename = "batchSize")]
    pub batch_size: isize,
    #[serde(rename = "queueSize")]
    pub queue_size: isize,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "maxRetry")]
    pub max_retry: isize,
    #[serde(rename = "retryInterval")]
    pub retry_intvl: Duration,
    #[serde(rename = "string")]
    pub proxy: String,
    #[serde(skip)]
    pub transport: Option<Arc<dyn RoundTripper>>,
    #[serde(rename = "httpTimeout")]
    pub http_timeout: Duration,

    // How long a spare worker stays after the last worker was started while the queue is short: zero is 30 seconds.
    #[serde(skip)]
    pub idle_worker_lifetime: Duration,

    // Custom logger
    #[serde(skip)]
    pub log_once_if: Option<LogOnceFn>,
}
