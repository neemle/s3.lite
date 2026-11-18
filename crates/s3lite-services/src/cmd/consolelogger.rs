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
    pub(crate) fn set_value(&mut self, v: log::Info) {
        let p = self.pos;
        self.buf[p] = Some(v);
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
pub fn new_console_logger(_ctx: &Ctx, w: Box<dyn std::io::Write + Send + Sync>) -> Arc<HTTPConsoleLoggerSys> {
    Arc::new(HTTPConsoleLoggerSys {
        total_messages: AtomicI64::new(0),
        failed_messages: AtomicI64::new(0),
        rw_mutex: parking_lot::RwLock::new(()),
        pubsub: pubsub::new::<log::Info, admin_types::LogMask>(8),
        console: console::new(w),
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
        let sys = self;
        if !runtime.is_dist_erasure.load(Ordering::SeqCst) {
            *sys.node_name.lock() = String::new();
            return;
        }

        let host = match xnet::parse_host(&runtime.local_node_name.read()) {
            Ok(h) => h,
            Err(error) => {
                logger::fatal_if(Some(&error), "Unable to start console logging subsystem", &[]);
                return;
            }
        };

        *sys.node_name.lock() = host.name;
    }

    /// HasLogListeners returns true if console log listeners are registered
    /// for this node or peers
    pub(crate) fn has_log_listeners(&self) -> bool {
        // sys != nil && ...
        self.pubsub.subscribers() > 0
    }

    /// Subscribe starts console logging for this node.
    pub async fn subscribe(self: &Arc<Self>, sub_ch: tokio::sync::mpsc::Sender<log::Info>, done_ch: CancellationToken, node: &str, last: i32, log_kind: admin_types::LogMask, filter: Option<Box<dyn Fn(&log::Info) -> bool + Send + Sync>>) -> Result<()> {
        let sys = self;
        let mut last = last;
        // Enable console logging for remote client.
        if !sys.has_log_listeners() {
            let _ = logger::add_system_target(&GLOBAL_CONTEXT, sys.clone()).await;
        }

        let mut count: usize = 0;
        // by default send all console logs in the ring buffer unless node or limit query parameters
        // are set.
        if last > DEFAULT_LOG_BUFFER_COUNT as i32 || last <= 0 {
            last = DEFAULT_LOG_BUFFER_COUNT as i32;
        }
        let last = last as usize;

        let mut last_n: Vec<log::Info> = vec![log::Info::default(); last];
        {
            let _g = sys.rw_mutex.read();
            sys.log_buf.lock().execute(|p| {
                if let Some(lg) = p
                    && lg.send_log(node, log_kind) {
                        last_n[count % last] = lg.clone();
                        count += 1;
                    }
            });
        }
        // send last n console log messages in order filtered by node
        if count > 0 {
            for i in 0..last {
                let entry = last_n[(count + i) % last].clone();
                if entry == log::Info::default() {
                    continue;
                }
                tokio::select! {
                    _ = sub_ch.send(entry) => {}
                    _ = done_ch.cancelled() => {
                        return Ok(());
                    }
                }
            }
        }
        sys.pubsub.subscribe(admin_types::LOG_MASK_ALL, sub_ch, done_ch, filter.map(|f| -> Arc<dyn Fn(&log::Info) -> bool + Send + Sync> { Arc::from(f) }))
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
        let sys = self;
        let mut logs: Vec<log::Entry> = Vec::new();
        {
            let _g = sys.rw_mutex.read();
            sys.log_buf.lock().execute(|p| {
                if let Some(lg) = p
                    && lg.entry != log::Entry::default() {
                        logs.push(lg.entry.clone());
                    }
            });
        }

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
        let sys = self;
        let mut lg = log::Info::default();
        if let Some(e) = entry.downcast_ref::<log::Entry>() {
            lg = log::Info { entry: e.clone(), node_name: sys.node_name.lock().clone(), ..Default::default() };
        } else if let Some(e) = entry.downcast_ref::<String>() {
            lg = log::Info { console_msg: e.clone(), node_name: sys.node_name.lock().clone(), ..Default::default() };
        }
        sys.total_messages.fetch_add(1, Ordering::SeqCst);

        sys.pubsub.publish(lg.clone());
        {
            let _g = sys.rw_mutex.write();
            // add log to ring buffer
            let mut buffer = sys.log_buf.lock();
            buffer.set_value(lg);
            buffer.next();
        }
        let error = sys.console.deliver_entry(entry);
        if error.is_err() {
            sys.failed_messages.fetch_add(1, Ordering::SeqCst);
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
