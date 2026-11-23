use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::io::{Read, Write};
use std::path::Path;

// NSQ constants
/// Largest response frame accepted from an nsqd (the answer to a PUB is "OK" or a short error text).
pub const MAX_RESPONSE_FRAME: usize = 16 << 20;

pub(crate) const NSQ_ADDRESS: &str = "nsqd_address";

pub(crate) const NSQ_TOPIC: &str = "topic";

pub(crate) const NSQTLS: &str = "tls";

pub(crate) const NSQTLS_SKIP_VERIFY: &str = "tls_skip_verify";

pub(crate) const NSQ_QUEUE_DIR: &str = "queue_dir";

pub(crate) const NSQ_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ENV_NSQ_ENABLE: &str = "S3LITE_NOTIFY_NSQ_ENABLE";

pub(crate) const ENV_NSQ_ADDRESS: &str = "S3LITE_NOTIFY_NSQ_NSQD_ADDRESS";

pub(crate) const ENV_NSQ_TOPIC: &str = "S3LITE_NOTIFY_NSQ_TOPIC";

pub(crate) const ENV_NSQTLS: &str = "S3LITE_NOTIFY_NSQ_TLS";

pub(crate) const ENV_NSQTLS_SKIP_VERIFY: &str = "S3LITE_NOTIFY_NSQ_TLS_SKIP_VERIFY";

pub(crate) const ENV_NSQ_QUEUE_DIR: &str = "S3LITE_NOTIFY_NSQ_QUEUE_DIR";

pub(crate) const ENV_NSQ_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_NSQ_QUEUE_LIMIT";
