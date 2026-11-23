use parking_lot::Mutex as PMutex;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::ResponseSink;
use crate::internal::s3select::select::BUF_POOL;
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::Duration;
use std::io::Write;
use tokio::time::{Instant, interval_at};
use crate::internal::s3select::message::progress_source::ProgressSource;

impl<F: Fn() -> (i64, i64) + Send + Sync> ProgressSource for F {
    fn bytes(&self) -> (i64, i64) {
        self()
    }
}
