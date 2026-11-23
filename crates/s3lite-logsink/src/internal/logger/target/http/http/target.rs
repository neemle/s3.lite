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
use crate::internal::logger::target::http::http::constants::{CONTENT_TYPE, HTTP_LOGGER_EXTENSION, SRV_DEPLOYMENT_ID, SRV_VERSION, STATUS_CLOSED, STATUS_OFFLINE, STATUS_ONLINE, WEBHOOK_EVENT_PAYLOAD_COUNT};
use crate::internal::logger::target::http::http::log_chan::LogChan;
use crate::internal::logger::target::http::http::payload::Payload;
use crate::internal::logger::target::http::http::block_batch::entry_to_value;
use crate::internal::logger::target::http::http::config::Config;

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
    pub(super) workers: AtomicI64,
    pub(super) max_workers: i64,

    // workerStartMu sync.Mutex
    pub(super) last_started: parking_lot::Mutex<Instant>,

    pub(super) tracker: TaskTracker, // one token per running worker; Cancel waits for all of them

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

impl Target {
// Name returns the name of the target
    pub fn name(&self) -> String {
        "minio-http-".to_string() + &self.config.name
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

pub(crate) async fn init_disk_store(self: &Arc<Self>, ctx: CancellationToken) -> Result<()> {
        // ctx, cancel := context.WithCancel(ctx)
        let ctx = ctx.child_token();
        *self.store_ctx_cancel.lock() = Some(ctx.clone());

        let queue_store = Arc::new(store::new_queue_store::<Value>(
            &Path::new(&self.config.queue_dir).join(self.name()).to_string_lossy().to_string(),
            self.config.queue_size as u64,
            HTTP_LOGGER_EXTENSION,
        ));

        if let Err(error) = queue_store.open() {
            ctx.cancel();
            return Err(anyhow!("unable to initialize the queue store of {} webhook: {}", self.name(), error));
        }

        *self.store.write() = Some(queue_store.clone());
        // The writer may immediately consume entries migrated from an old target.
        *self.last_started.lock() = Instant::now();
        {
            let me = self.clone();
            let queue_context = ctx.clone();
            tokio::task::spawn_blocking(move || me.start_queue_processor(queue_context, true));
        }
        store::stream_items(queue_store as Arc<dyn store::Store<Value>>, self.clone(), ctx, self.store_log_once());

        Ok(())
    }

// storeLogOnce adapts the configured log-once callback to what the queue store streams errors into.
    pub(super) fn store_log_once(&self) -> crate::internal::logger::LogOnce {
        let f = self.config.log_once_if.clone();
        Arc::new(move |context, error, id, _| {
            if let Some((f, error)) = f.as_ref().zip(error) {
                f(context.to_token(), error, id);
            }
        })
    }

pub(crate) async fn init_memory_store(self: &Arc<Self>, ctx: CancellationToken) -> Result<()> {
        let ctx = ctx.child_token();
        *self.store_ctx_cancel.lock() = Some(ctx.clone());
        *self.last_started.lock() = Instant::now();
        {
            let me = self.clone();
            let queue_context = ctx;
            tokio::task::spawn_blocking(move || me.start_queue_processor(queue_context, true));
        }
        Ok(())
    }

pub async fn send(&self, ctx: CancellationToken, payload: &Payload<'_>, timeout: Duration) -> Result<()> {
        let result = self.send_(ctx, payload, timeout).await;
        // defer func() { ... }()
        match &result {
            Err(error) => {
                if xnet::is_network_or_host_down(error, false) {
                    self.set_status_unless_closed(STATUS_OFFLINE);
                }
                self.failed_messages.fetch_add(payload.count as i64, Ordering::SeqCst);
            }
            Ok(()) => {
                self.set_status_unless_closed(STATUS_ONLINE);
            }
        }
        result
    }

// setStatusUnlessClosed records the result of a send. A send that was in flight while Cancel ran must not turn the
    // closed target back into an online one (it would then keep its entries instead of handing them to the migrate
    // target, and drop them once its queue is closed).
    pub(super) fn set_status_unless_closed(&self, status: i32) {
        let _ = self.status.try_update(Ordering::SeqCst, Ordering::SeqCst, |current| if current == STATUS_CLOSED { None } else { Some(status) });
    }

pub(super) async fn send_(&self, ctx: CancellationToken, payload: &Payload<'_>, timeout: Duration) -> Result<()> {
        // ctx, cancel := context.WithTimeout(ctx, timeout); defer cancel()
        let ctx = ctx.child_token();
        let _cancel = ctx.clone().drop_guard();

        let request = self.build_request(payload)?;
        let transport = self.config.transport.clone().unwrap_or_else(|| DEFAULT_TRANSPORT.clone());
        let sent = tokio::select! {
            result = tokio::time::timeout(timeout, transport.round_trip(request)) => {
                result.unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
            }
            _ = ctx.cancelled() => Err(anyhow!("context canceled")),
        };
        // The response is buffered by the transport: nothing is left to drain.
        let response = sent.map_err(|error| {
            anyhow!("{} returned '{}', please check your endpoint configuration", self.endpoint(), error)
        })?;
        self.check_status(response.status())
    }

// buildRequest is the POST of one payload with the headers the log endpoint expects.
    pub(super) fn build_request(&self, payload: &Payload<'_>) -> Result<::http::Request<Bytes>> {
        let mut req = ::http::Request::post(self.endpoint())
            .header(WEBHOOK_EVENT_PAYLOAD_COUNT, payload.count.to_string())
            .header(SRV_VERSION, logger::server_version())
            .header(SRV_DEPLOYMENT_ID, logger::deployment_id())
            // Set user-agent to indicate s3.lite release
            // version to the configured log endpoint
            .header("User-Agent", self.config.user_agent.as_str());
        if payload.content_type != "" {
            req = req.header(CONTENT_TYPE, payload.content_type);
        }
        if self.config.auth_token != "" {
            req = req.header("Authorization", self.config.auth_token.as_str());
        }
        req.body(Bytes::copy_from_slice(payload.bytes))
            .map_err(|error| anyhow!("invalid configuration for '{}'; {}", self.endpoint(), error))
    }

pub(super) fn check_status(&self, status: ::http::StatusCode) -> Result<()> {
        if status.is_success() {
            // accepted HTTP status codes.
            return Ok(());
        } else if status == ::http::StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "{} returned '{}', please check if your auth token is correctly set", self.endpoint(), status
            ));
        }
        Err(anyhow!("{} returned '{}', please check your endpoint configuration", self.endpoint(), status))
    }
}
