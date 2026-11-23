use crate::pkg::net as xnet;
use crate::internal::logger::target::loggertypes as types;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use crossbeam_channel::{Receiver, Sender, bounded};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use crate::internal::{once, store};
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use std::time::Duration;
use std::path::Path;
use crate::internal::logger::target::stored::existing_only;

// the suffix for the configured queue dir where the logs will be persisted.
pub(crate) const KAFKA_LOGGER_EXTENSION: &str = ".kafka.log";

pub(crate) const STATUS_OFFLINE: i32 = 1;

pub(crate) const STATUS_ONLINE: i32 = 2;
