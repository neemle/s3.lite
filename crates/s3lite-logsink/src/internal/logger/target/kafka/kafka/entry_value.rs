use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64};
use crossbeam_channel::bounded;
use serde_json::Value;
use tokio_util::task::TaskTracker;
use crate::internal::once;
use anyhow::anyhow;
use crate::internal::logger::target::kafka::kafka::STATUS_OFFLINE;
use crate::internal::logger::target::kafka::kafka::Config;
use crate::internal::logger::target::kafka::kafka::Target;
use super::producer::{ConnectProducer, connect_producer};

// New initializes a new logger target which
// sends log over http to the specified endpoint
pub fn new(config: Config) -> Arc<Target> {
    new_with_connector(config, Box::new(connect_producer))
}

pub(super) fn new_with_connector(config: Config, connect_producer: Box<ConnectProducer>) -> Arc<Target> {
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
        connect_producer,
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
