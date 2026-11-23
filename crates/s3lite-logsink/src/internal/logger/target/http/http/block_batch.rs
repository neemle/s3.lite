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
use crate::internal::logger::target::http::http::constants::{LOG_CH_BUFFERS, LOG_CH_LOCK, MAX_WORKERS, MAX_WORKERS_WITH_BATCH_EVENTS, STATUS_OFFLINE};
use crate::internal::logger::target::http::http::log_chan::LogChan;
use crate::internal::logger::target::http::http::config::Config;
use crate::internal::logger::target::http::http::target::Target;

// run a future to completion from a blocking (processor) thread.
pub(super) fn block_on<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

// entryToValue converts a log entry handed to the logger Target interface into its JSON value.
pub(super) fn entry_to_value(entry: &dyn std::any::Any) -> Result<Value> {
    if let Some(value) = entry.downcast_ref::<Value>() {
        return Ok(value.clone());
    }
    if let Some(log_entry) = entry.downcast_ref::<crate::admin_types::logger::log::Entry>() {
        return serde_json::to_value(log_entry).map_err(Error::from);
    }
    if let Some(audit_entry) = entry.downcast_ref::<crate::admin_types::logger::audit::Entry>() {
        return serde_json::to_value(audit_entry).map_err(Error::from);
    }
    Err(anyhow!("unexpected log entry structure"))
}

// The number of events a stored entry holds: the name of a batch is `<count>:<name>`, any other entry holds one.
pub(super) fn batch_count(name: &str) -> Result<isize> {
    match name.split(':').collect::<Vec<&str>>().as_slice() {
        [count, _] => count.parse::<isize>().map_err(Error::from),
        _ => Ok(1),
    }
}

// CreateOrAdjustGlobalBuffer will create or adjust the global log entry buffers
// which are used to migrate log entries between old and new targets.
pub fn create_or_adjust_global_buffer(current_tgt: &Target, new_tgt: &Target) {
    let _l = LOG_CH_LOCK.lock();
    let mut bufs = LOG_CH_BUFFERS.lock();

    let mut required_cap: isize = current_tgt.config.queue_size + (current_tgt.config.batch_size * (current_tgt.max_workers as isize));
    let name = new_tgt.name();

    let current_buff = bufs.get(&name).cloned();
    let current_cap: isize = match &current_buff {
        None => {
            bufs.insert(name.clone(), bounded(required_cap as usize));
            required_cap
        }
        Some(cb) => {
            required_cap += cb.1.len() as isize;
            cb.1.capacity().unwrap_or(0) as isize
        }
    };

    if required_cap > current_cap {
        let replacement: LogChan = bounded(required_cap as usize);
        let sender = replacement.0.clone();
        bufs.insert(name, replacement);
        // (a buffer is only replaced when there is one: a new buffer has the capacity that was asked for)
        current_buff.iter().for_each(|cb| move_queued(&cb.1, &sender));
    }
}

// moveQueued drains everything queued in `from` into `to`.
fn move_queued(from: &Receiver<Value>, to: &Sender<Value>) {
    while let Ok(value) = from.try_recv() {
        let _ = to.send(value);
    }
}

// batchWorkerLimit is the worker limit of a target: batches above 100 events use fewer workers; a missing batch
// size (or a negative one) is normalised to 1.
fn batch_worker_limit(config: &mut Config) -> i64 {
    if config.batch_size > 100 {
        return MAX_WORKERS_WITH_BATCH_EVENTS;
    }
    if config.batch_size <= 0 {
        config.batch_size = 1;
    }
    MAX_WORKERS
}

// New initializes a new logger target which
// sends log over http to the specified endpoint
pub fn new(config: Config) -> Result<Arc<Target>> {
    let mut config = config;
    let Some(endpoint) = config.endpoint.as_ref().map(|url| url.string()) else { return Err(anyhow!("the endpoint of a webhook target is not set")) };
    let max_workers_n = batch_worker_limit(&mut config);
    let payload_type = if config.batch_size > 1 { String::new() } else { "application/json".to_string() };

    let log_ch = bounded::<Value>(config.queue_size.max(0) as usize);
    let batch_size = config.batch_size;
    let http_timeout = config.http_timeout;
    let target = Arc::new_cyclic(|self_ref| Target {
        total_messages: AtomicI64::new(0),
        failed_messages: AtomicI64::new(0),
        status: AtomicI32::new(STATUS_OFFLINE),
        workers: AtomicI64::new(0),
        max_workers: max_workers_n,
        last_started: parking_lot::Mutex::new(Instant::now()),
        tracker: TaskTracker::new(),
        log_ch: parking_lot::RwLock::new(Some(log_ch)),
        migrate_target: parking_lot::Mutex::new(None),
        batch_size,
        payload_type,
        store: parking_lot::RwLock::new(None),
        store_ctx_cancel: parking_lot::Mutex::new(None),
        init_queue_once: once::Init::default(),
        config,
        http_timeout,
        self_ref: self_ref.clone(),
        endpoint,
    });

    // Go copies a configured `*http.Transport` and sets `Config.Proxy` on the copy. The transport here is an opaque
    // `RoundTripper` (the settings of the transport behind it are not reachable) and, as before, `Config.Proxy` is
    // not applied to it; the default transport honours the proxy environment variables.
    Ok(target)
}
