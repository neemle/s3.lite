//! PORT OF go-src/cmd/consolelogger.go (205 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::admin_types;
use crate::admin_types::logger::log;
use crate::internal::logger;
use crate::internal::logger::target::console;
use crate::internal::logger::target::loggertypes as types;
use crate::internal::pubsub;
use crate::pkg::net as xnet;

/// What a console log subscriber wants to receive: the node, the number of buffered messages to start with, the log kinds
/// and an optional filter.
pub struct LogSubscription<'a> {
    pub node: &'a str,
    pub last: i32,
    pub log_kind: admin_types::LogMask,
    pub filter: Option<Box<dyn Fn(&log::Info) -> bool + Send + Sync>>,
}

/// number of log messages to buffer
pub(crate) const DEFAULT_LOG_BUFFER_COUNT: usize = 10000;

/// Minimal stand-in for Go's container/ring (fixed-size circular list).
// TODO(port): container/ring has no std equivalent; this keeps the same Value/Next/Do semantics.
pub(crate) struct RingRing {
    pub buf: Vec<Option<log::Info>>,
    pub pos: usize,
}

impl RingRing {
    pub fn new(n: usize) -> RingRing {
        RingRing { buf: vec![None; n], pos: 0 }
    }
    /// r.Value = v
    pub(crate) fn set_value(&mut self, value: log::Info) {
        self.buf[self.pos] = Some(value);
    }
    /// r = r.Next()
    pub fn next(&mut self) {
        self.pos = (self.pos + 1) % self.buf.len();
    }
    /// r.Do(f): calls f on each element starting at the current position
    pub fn execute<F: FnMut(Option<&log::Info>)>(&self, mut f: F) {
        let n = self.buf.len();
        for i in 0..n {
            f(self.buf[(self.pos + i) % n].as_ref());
        }
    }
}

/// HTTPConsoleLoggerSys holds global console logger state
// TODO(port): embedded sync.RWMutex is kept as a marker; mutable fields have their own inner locks.
pub struct HTTPConsoleLoggerSys {
    pub total_messages: AtomicI64,
    pub failed_messages: AtomicI64,

    pub rw_mutex: parking_lot::RwLock<()>,
    pub pubsub: Arc<pubsub::PubSub<log::Info, admin_types::LogMask>>,
    pub console: Box<console::Target>,
    pub node_name: parking_lot::Mutex<String>,
    pub(crate) log_buf: parking_lot::Mutex<RingRing>,
}

/// NewConsoleLogger - creates new HTTPConsoleLoggerSys with all nodes subscribed to
/// the console logging pub sub system
pub fn new_console_logger(_ctx: &Ctx, writer: Box<dyn std::io::Write + Send + Sync>) -> Arc<HTTPConsoleLoggerSys> {
    Arc::new(HTTPConsoleLoggerSys {
        total_messages: AtomicI64::new(0),
        failed_messages: AtomicI64::new(0),
        rw_mutex: parking_lot::RwLock::new(()),
        pubsub: pubsub::new::<log::Info, admin_types::LogMask>(8),
        console: console::new(writer),
        node_name: parking_lot::Mutex::new(String::new()),
        log_buf: parking_lot::Mutex::new(RingRing::new(DEFAULT_LOG_BUFFER_COUNT)),
    })
}

impl HTTPConsoleLoggerSys {
    /// IsOnline always true in case of console logger
    pub fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }

    /// SetNodeName - sets the node name if any after distributed setup has initialized
    pub fn set_node_name(&self, runtime: &RuntimeState) {
        if !runtime.is_dist_erasure.load(Ordering::SeqCst) {
            *self.node_name.lock() = String::new();
            return;
        }

        let host = match xnet::parse_host(&runtime.local_node_name.read()) {
            Ok(host) => host,
            Err(error) => {
                logger::fatal_if(Some(&error), "Unable to start console logging subsystem", &[]);
                return;
            }
        };

        *self.node_name.lock() = host.name;
    }

    /// HasLogListeners returns true if console log listeners are registered
    /// for this node or peers
    pub(crate) fn has_log_listeners(&self) -> bool {
        // sys != nil && ...
        self.pubsub.subscribers() > 0
    }

    /// Subscribe starts console logging for this node.
    pub async fn subscribe(self: &Arc<Self>, sender: tokio::sync::mpsc::Sender<log::Info>, done: CancellationToken, subscription: LogSubscription<'_>) -> Result<()> {
        // Enable console logging for remote client.
        if !self.has_log_listeners() {
            let _ = logger::add_system_target(&GLOBAL_CONTEXT, self.clone()).await;
        }

        // by default send all console logs in the ring buffer unless node or limit query parameters
        // are set.
        let last = if subscription.last > DEFAULT_LOG_BUFFER_COUNT as i32 || subscription.last <= 0 { DEFAULT_LOG_BUFFER_COUNT } else { subscription.last as usize };

        // send last n console log messages in order filtered by node
        for entry in self.last_entries(subscription.node, subscription.log_kind, last) {
            tokio::select! {
                _ = sender.send(entry) => {}
                _ = done.cancelled() => {
                    return Ok(());
                }
            }
        }
        self.pubsub.subscribe(admin_types::LOG_MASK_ALL, sender, done, subscription.filter.map(|filter| -> Arc<dyn Fn(&log::Info) -> bool + Send + Sync> { Arc::from(filter) }))
    }

    /// The last `last` console log messages for the node, oldest first.
    fn last_entries(&self, node: &str, log_kind: admin_types::LogMask, last: usize) -> Vec<log::Info> {
        let mut last_n: Vec<log::Info> = vec![log::Info::default(); last];
        let mut count: usize = 0;
        {
            let _guard = self.rw_mutex.read();
            self.log_buf.lock().execute(|slot| {
                let Some(info) = slot.filter(|info| info.send_log(node, log_kind)) else {
                    return;
                };
                last_n[count % last] = info.clone();
                count += 1;
            });
        }
        if count == 0 {
            return Vec::new();
        }
        (0..last).map(|offset| last_n[(count + offset) % last].clone()).filter(|entry| *entry != log::Info::default()).collect()
    }

    /// Init if HTTPConsoleLoggerSys is valid, always returns nil right now
    pub fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    /// Endpoint - dummy function for interface compatibility
    pub fn endpoint(&self) -> String {
        self.console.endpoint()
    }

    /// String - stringer function for interface compatibility
    pub fn string(&self) -> String {
        logger::CONSOLE_LOGGER_TGT.to_string()
    }

    /// Stats returns the target statistics.
    pub fn stats(&self) -> types::TargetStats {
        types::TargetStats {
            total_messages: self.total_messages.load(Ordering::SeqCst),
            failed_messages: self.failed_messages.load(Ordering::SeqCst),
            queue_length: 0,
            ..Default::default()
        }
    }

    /// Content returns the console stdout log
    pub fn content(&self) -> Vec<log::Entry> {
        let mut logs: Vec<log::Entry> = Vec::new();
        let _guard = self.rw_mutex.read();
        self.log_buf.lock().execute(|slot| {
            if let Some(info) = slot
                && info.entry != log::Entry::default()
            {
                logs.push(info.entry.clone());
            }
        });
        logs
    }

    /// Cancel - cancels the target
    pub fn cancel(&self) {
    }

    /// Type - returns type of the target
    pub fn type_(&self) -> types::TargetType {
        types::TARGET_CONSOLE
    }

    /// Send log message 'e' to console and publish to console
    /// log pubsub system
    // entry is `any` in Go: either a log.Entry or a String.
    pub async fn deliver_entry(&self, ctx: &Ctx, entry: &(dyn std::any::Any + Send + Sync)) -> Result<()> {
        self.send_entry(ctx, entry)
    }

    fn send_entry(&self, _ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        let mut info = log::Info::default();
        if let Some(log_entry) = entry.downcast_ref::<log::Entry>() {
            info = log::Info { entry: log_entry.clone(), node_name: self.node_name.lock().clone(), ..Default::default() };
        } else if let Some(message) = entry.downcast_ref::<String>() {
            info = log::Info { console_msg: message.clone(), node_name: self.node_name.lock().clone(), ..Default::default() };
        }
        self.total_messages.fetch_add(1, Ordering::SeqCst);

        self.pubsub.publish(info.clone());
        {
            let _guard = self.rw_mutex.write();
            // add log to ring buffer
            let mut buffer = self.log_buf.lock();
            buffer.set_value(info);
            buffer.next();
        }
        let error = self.console.deliver_entry(entry);
        if error.is_err() {
            self.failed_messages.fetch_add(1, Ordering::SeqCst);
        }
        error
    }
}

// Target interface (logger::Target): forwards to the inherent methods above.
#[async_trait::async_trait]
impl logger::Target for HTTPConsoleLoggerSys {
    fn string(&self) -> String {
        HTTPConsoleLoggerSys::string(self)
    }
    fn endpoint(&self) -> String {
        HTTPConsoleLoggerSys::endpoint(self)
    }
    fn stats(&self) -> types::TargetStats {
        HTTPConsoleLoggerSys::stats(self)
    }
    async fn initialize(&self, ctx: &Ctx) -> Result<()> {
        HTTPConsoleLoggerSys::initialize(self, ctx)
    }
    fn is_online(&self, ctx: &Ctx) -> bool {
        HTTPConsoleLoggerSys::is_online(self, ctx)
    }
    fn cancel(&self) {
        HTTPConsoleLoggerSys::cancel(self)
    }
    fn deliver_entry(&self, ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        self.send_entry(ctx, entry)
    }
    fn type_(&self) -> types::TargetType {
        HTTPConsoleLoggerSys::type_(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
