use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::internal::logger::target::loggertypes as types;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use crate::internal::{once, store};
use tokio_util::task::TaskTracker;
use crate::internal::logger::target::http::http::constants::STATUS_ONLINE;
use crate::internal::logger::target::http::http::LogChan;
use crate::internal::logger::target::http::http::block_batch::entry_to_value;
use crate::internal::logger::target::http::http::Config;

// Target implements logger.Target and sends the json
// format of a log entry to the configured http endpoint.
// An internal buffer of logs is maintained but when the
// buffer is full, new logs are just ignored and an error
// is returned to the caller.
pub struct Target {
    pub(super) total_messages: AtomicI64,
    pub(super) failed_messages: AtomicI64,
    pub(super) status: AtomicI32,

    // Worker control
    pub(super) max_workers: i64,

    // workerStartMu sync.Mutex
    pub(super) last_started: parking_lot::Mutex<Instant>,

    pub(super) tracker: TaskTracker, // one token per scheduled worker; Cancel waits for all of them

    // Channel of log entries.
    // Reading logCh must hold read lock on logChMu (to avoid read race)
    // Sending a value on logCh must hold read lock on logChMu (to avoid closing)
    // (logChMu is the RwLock around logCh)
    pub(super) log_ch: parking_lot::RwLock<Option<LogChan>>,

    // If this webhook is being re-configured we will
    // assign the new webhook target to this field.
    // The Send() method will then re-direct entries
    // to the new target when the current one
    // has been set to status "statusClosed".
    // Once the glogal target slice has been migrated
    // the current target will stop receiving entries.
    pub(super) migrate_target: parking_lot::Mutex<Option<Arc<Target>>>,

    // Number of events per HTTP send to webhook target
    // this is ideally useful only if your endpoint can
    // support reading multiple events on a stream for example
    // like : Splunk HTTP Event collector, if you are unsure
    // set this to '1'.
    pub(super) batch_size: isize,
    pub(super) payload_type: String,

    // store to persist and replay the logs to the target
    // to avoid missing events when the target is down.
    pub(super) store: parking_lot::RwLock<Option<Arc<dyn store::Store<Value> + Send + Sync>>>,
    pub(super) store_ctx_cancel: parking_lot::Mutex<Option<CancellationToken>>,

    pub(super) init_queue_once: once::Init,

    pub(super) config: Config,
    pub(super) http_timeout: Duration,

    // weak handle on the owning Arc (set by New); lets the logger::Target interface reach Init(self: &Arc<Self>).
    pub(super) self_ref: std::sync::Weak<Target>,

    // the endpoint of the configuration, which New insists on
    pub(super) endpoint: String,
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

/// What stands before the configured name in the name of a webhook target.
pub(crate) const NAME_PREFIX: &str = "s3lite-http-";

/// What stands before the configured name in the directory of a target's queue: the vendor name, because the directory holds
/// stored entries that an earlier server of that name queued.
pub(crate) static QUEUE_DIR_PREFIX: Ident = Ident::name("-http-");

impl Target {
// Name returns the name of the target
    pub fn name(&self) -> String {
        NAME_PREFIX.to_string() + &self.config.name
    }

// Type - returns type of the target
    pub fn type_(&self) -> types::TargetType {
        types::TARGET_HTTP
    }

// Endpoint returns the backend endpoint
    pub fn endpoint(&self) -> String {
        self.endpoint.clone()
    }

pub fn string(&self) -> String {
        self.config.name.clone()
    }

// IsOnline returns true if the target is reachable using a cached value
    pub fn is_online(&self, _ctx: CancellationToken) -> bool {
        self.status.load(Ordering::SeqCst) == STATUS_ONLINE
    }

// Stats returns the target statistics.
    pub fn stats(&self) -> types::TargetStats {
        let queue_length = {
            let guard = self.log_ch.read();
            match &*guard {
                Some((_, receiver)) => receiver.len(),
                None => 0,
            }
        };
        

        types::TargetStats {
            total_messages: self.total_messages.load(Ordering::SeqCst),
            failed_messages: self.failed_messages.load(Ordering::SeqCst),
            queue_length: queue_length as isize,
        }
    }

// AssignMigrateTarget assigns a target
    // which will eventually replace the current target.
    pub fn assign_migrate_target(&self, migrate_tgt: Arc<Target>) {
        *self.migrate_target.lock() = Some(migrate_tgt);
    }

// Init validate and initialize the http target
    pub async fn initialize(self: &Arc<Self>, ctx: &Ctx) -> Result<()> {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        if self.config.queue_dir != "" {
            let me = self.clone();
            return self.init_queue_once.do_with_context(ctx, move |context| async move { me.init_disk_store(context).await }).await;
        }
        let me = self.clone();
        self.init_queue_once.do_with_context(ctx, move |context| async move { me.init_memory_store(context).await }).await
    }
}
