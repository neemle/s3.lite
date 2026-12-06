use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use std::collections::HashMap;
use std::sync::LazyLock;
use crate::internal::logger::target::http::http::LogChan;

// Header names of the webhook request (the http crate owns the full header tables; the values are wire contract).
pub(super) const CONTENT_TYPE: &str = "Content-Type";

pub(super) static WEBHOOK_EVENT_PAYLOAD_COUNT: Ident = Ident::header("webhook-payload-count");

pub(super) static SRV_VERSION: Ident = Ident::header("version");

pub(super) static SRV_DEPLOYMENT_ID: Ident = Ident::header("deployment-id");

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
