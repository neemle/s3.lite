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

// Payload is one webhook request body: `count` events encoded in `bytes`, sent with the given content type.
pub struct Payload<'a> {
    pub bytes: &'a [u8],
    pub count: isize,
    pub content_type: &'a str,
}
