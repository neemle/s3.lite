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
use crate::internal::logger::target::kafka::kafka::constants::STATUS_OFFLINE;
use crate::internal::logger::target::kafka::kafka::config::Config;
use crate::internal::logger::target::kafka::kafka::target::Target;

// New initializes a new logger target which
// sends log over http to the specified endpoint
pub fn new(config: Config) -> Arc<Target> {
    let target = Arc::new_cyclic(|self_ref| Target {
        status: AtomicI32::new(STATUS_OFFLINE),
        total_messages: AtomicI64::new(0),
        failed_messages: AtomicI64::new(0),
        tracker: TaskTracker::new(),
        log_ch: parking_lot::RwLock::new(Some(bounded::<Value>(config.queue_size.max(0) as usize))),
        store: parking_lot::RwLock::new(None),
        store_ctx_cancel: parking_lot::Mutex::new(None),
        init_kafka_once: once::Init::default(),
        init_queue_store_once: once::Init::default(),
        producer: parking_lot::Mutex::new(None),
        kconfig: config,
        self_ref: self_ref.clone(),
    });
    target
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
