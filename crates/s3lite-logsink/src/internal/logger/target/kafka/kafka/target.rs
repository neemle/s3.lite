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
use crate::internal::logger::target::kafka::kafka::log_chan::LogChan;
use crate::internal::logger::target::kafka::kafka::config::Config;
use crate::internal::logger::target::kafka::kafka::entry_value::entry_to_value;

// Target - Kafka target.
pub struct Target {
    pub(super) status: AtomicI32,

    pub(super) total_messages: AtomicI64,
    pub(super) failed_messages: AtomicI64,

    pub(super) tracker: TaskTracker, // one token per running logger loop; Cancel waits for it

    // Channel of log entries.
    // Reading logCh must hold read lock on logChMu (to avoid read race)
    // Sending a value on logCh must hold read lock on logChMu (to avoid closing)
    // (logChMu is the RwLock around logCh)
    pub(super) log_ch: parking_lot::RwLock<Option<LogChan>>,

    // store to persist and replay the logs to the target
    // to avoid missing events when the target is down.
    pub(super) store: parking_lot::RwLock<Option<Arc<dyn store::Store<Value> + Send + Sync>>>,
    pub(super) store_ctx_cancel: parking_lot::Mutex<Option<CancellationToken>>,

    pub(super) init_kafka_once: once::Init,
    pub(super) init_queue_store_once: once::Init,

    pub(super) producer: parking_lot::Mutex<Option<Arc<s3lite_kafka::Producer>>>,
    pub(super) kconfig: Config,

    // weak handle on the owning Arc (set by New); lets the logger::Target interface reach Init(self: &Arc<Self>).
    pub(super) self_ref: std::sync::Weak<Target>,
}

impl store::Target for Target {
    fn name(&self) -> String {
        Target::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        Target::send_from_store(self, key)
    }
}

// logger::Target interface: forwards to the inherent methods above.
#[async_trait::async_trait]
impl crate::internal::logger::Target for Target {
    fn string(&self) -> String {
        Target::string(self)
    }
    fn endpoint(&self) -> String {
        Target::endpoint(self)
    }
    fn stats(&self) -> types::TargetStats {
        Target::stats(self)
    }
    async fn initialize(&self, ctx: &Ctx) -> Result<()> {
        // the owning Arc outlives every call made through it; a dropped one has nothing to initialize
        let initialized = futures::future::OptionFuture::from(self.self_ref.upgrade().map(|me| async move { Target::initialize(&me, ctx).await })).await;
        initialized.unwrap_or(Err(anyhow!("target was dropped")))
    }
    fn is_online(&self, ctx: &Ctx) -> bool {
        Target::is_online(self, ctx.to_token())
    }
    fn cancel(&self) {
        Target::cancel(self)
    }
    fn deliver_entry(&self, ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        Target::deliver_entry(self, ctx.to_token(), entry_to_value(entry)?)
    }
    fn type_(&self) -> types::TargetType {
        Target::type_(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
