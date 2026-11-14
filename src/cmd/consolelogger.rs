//! PORT OF go-src/cmd/consolelogger.go (205 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::Context;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::madmin;
use crate::madmin::logger::log;
use crate::internal::logger;
use crate::internal::logger::target::console;
use crate::internal::logger::target::loggertypes as types;
use crate::internal::pubsub;
use crate::pkg::net as xnet;

/// number of log messages to buffer
pub const defaultLogBufferCount: usize = 10000;

/// Minimal stand-in for Go's container/ring (fixed-size circular list).
// TODO(port): container/ring has no std equivalent; this keeps the same Value/Next/Do semantics.
pub struct ring_Ring {
    pub buf: Vec<Option<log::Info>>,
    pub pos: usize,
}

impl ring_Ring {
    pub fn New(n: usize) -> ring_Ring {
        ring_Ring { buf: vec![None; n], pos: 0 }
    }
    /// r.Value = v
    pub fn SetValue(&mut self, v: log::Info) {
        let p = self.pos;
        self.buf[p] = Some(v);
    }
    /// r = r.Next()
    pub fn Next(&mut self) {
        self.pos = (self.pos + 1) % self.buf.len();
    }
    /// r.Do(f): calls f on each element starting at the current position
    pub fn Do<F: FnMut(Option<&log::Info>)>(&self, mut f: F) {
        let n = self.buf.len();
        for i in 0..n {
            f(self.buf[(self.pos + i) % n].as_ref());
        }
    }
}

/// HTTPConsoleLoggerSys holds global console logger state
// TODO(port): embedded sync.RWMutex is kept as a marker; mutable fields have their own inner locks.
pub struct HTTPConsoleLoggerSys {
    pub totalMessages: AtomicI64,
    pub failedMessages: AtomicI64,

    pub RWMutex: parking_lot::RwLock<()>,
    pub pubsub: Arc<pubsub::PubSub<log::Info, madmin::LogMask>>,
    pub console: Box<console::Target>,
    pub nodeName: parking_lot::Mutex<String>,
    pub logBuf: parking_lot::Mutex<ring_Ring>,
}

/// NewConsoleLogger - creates new HTTPConsoleLoggerSys with all nodes subscribed to
/// the console logging pub sub system
pub fn NewConsoleLogger(ctx: &Context, w: Box<dyn std::io::Write + Send + Sync>) -> Arc<HTTPConsoleLoggerSys> {
    Arc::new(HTTPConsoleLoggerSys {
        totalMessages: AtomicI64::new(0),
        failedMessages: AtomicI64::new(0),
        RWMutex: parking_lot::RwLock::new(()),
        pubsub: pubsub::New::<log::Info, madmin::LogMask>(8),
        console: console::New(w),
        nodeName: parking_lot::Mutex::new(String::new()),
        logBuf: parking_lot::Mutex::new(ring_Ring::New(defaultLogBufferCount)),
    })
}

impl HTTPConsoleLoggerSys {
    /// IsOnline always true in case of console logger
    pub fn IsOnline(&self, _ctx: &Context) -> bool {
        true
    }

    /// SetNodeName - sets the node name if any after distributed setup has initialized
    pub fn SetNodeName(&self, nodeName: &str) {
        let sys = self;
        if !globalIsDistErasure.load(Ordering::SeqCst) {
            *sys.nodeName.lock() = String::new();
            return;
        }

        let host = match xnet::ParseHost(&globalLocalNodeName.read()) {
            Ok(h) => h,
            Err(err) => {
                logger::FatalIf(Some(&err), "Unable to start console logging subsystem", &[]);
                return;
            }
        };

        *sys.nodeName.lock() = host.Name;
    }

    /// HasLogListeners returns true if console log listeners are registered
    /// for this node or peers
    pub fn HasLogListeners(&self) -> bool {
        // sys != nil && ...
        self.pubsub.Subscribers() > 0
    }

    /// Subscribe starts console logging for this node.
    pub async fn Subscribe(self: &Arc<Self>, subCh: tokio::sync::mpsc::Sender<log::Info>, doneCh: CancellationToken, node: &str, last: i32, logKind: madmin::LogMask, filter: Option<Box<dyn Fn(&log::Info) -> bool + Send + Sync>>) -> Result<()> {
        let sys = self;
        let mut last = last;
        // Enable console logging for remote client.
        if !sys.HasLogListeners() {
            let _ = logger::AddSystemTarget(&GlobalContext, sys.clone()).await;
        }

        let mut cnt: usize = 0;
        // by default send all console logs in the ring buffer unless node or limit query parameters
        // are set.
        if last > defaultLogBufferCount as i32 || last <= 0 {
            last = defaultLogBufferCount as i32;
        }
        let last = last as usize;

        let mut lastN: Vec<log::Info> = vec![log::Info::default(); last];
        {
            let _g = sys.RWMutex.read();
            sys.logBuf.lock().Do(|p| {
                if let Some(lg) = p {
                    if lg.SendLog(node, logKind) {
                        lastN[cnt % last] = lg.clone();
                        cnt += 1;
                    }
                }
            });
        }
        // send last n console log messages in order filtered by node
        if cnt > 0 {
            for i in 0..last {
                let entry = lastN[(cnt + i) % last].clone();
                if entry == log::Info::default() {
                    continue;
                }
                tokio::select! {
                    _ = subCh.send(entry) => {}
                    _ = doneCh.cancelled() => {
                        return Ok(());
                    }
                }
            }
        }
        sys.pubsub.Subscribe(madmin::LogMaskAll, subCh, doneCh, filter.map(|f| -> Arc<dyn Fn(&log::Info) -> bool + Send + Sync> { Arc::from(f) }))
    }

    /// Init if HTTPConsoleLoggerSys is valid, always returns nil right now
    pub fn Init(&self, _ctx: &Context) -> Result<()> {
        Ok(())
    }

    /// Endpoint - dummy function for interface compatibility
    pub fn Endpoint(&self) -> String {
        self.console.Endpoint()
    }

    /// String - stringer function for interface compatibility
    pub fn String(&self) -> String {
        logger::ConsoleLoggerTgt.to_string()
    }

    /// Stats returns the target statistics.
    pub fn Stats(&self) -> types::TargetStats {
        types::TargetStats {
            TotalMessages: self.totalMessages.load(Ordering::SeqCst),
            FailedMessages: self.failedMessages.load(Ordering::SeqCst),
            QueueLength: 0,
            ..Default::default()
        }
    }

    /// Content returns the console stdout log
    pub fn Content(&self) -> Vec<log::Entry> {
        let sys = self;
        let mut logs: Vec<log::Entry> = Vec::new();
        {
            let _g = sys.RWMutex.read();
            sys.logBuf.lock().Do(|p| {
                if let Some(lg) = p {
                    if lg.Entry != log::Entry::default() {
                        logs.push(lg.Entry.clone());
                    }
                }
            });
        }

        logs
    }

    /// Cancel - cancels the target
    pub fn Cancel(&self) {
    }

    /// Type - returns type of the target
    pub fn Type(&self) -> types::TargetType {
        types::TargetConsole
    }

    /// Send log message 'e' to console and publish to console
    /// log pubsub system
    // entry is `any` in Go: either a log.Entry or a String.
    pub async fn Send(&self, ctx: &Context, entry: &(dyn std::any::Any + Send + Sync)) -> Result<()> {
        self.sendEntry(ctx, entry)
    }

    fn sendEntry(&self, ctx: &Context, entry: &dyn std::any::Any) -> Result<()> {
        let sys = self;
        let mut lg = log::Info::default();
        if let Some(e) = entry.downcast_ref::<log::Entry>() {
            lg = log::Info { Entry: e.clone(), NodeName: sys.nodeName.lock().clone(), ..Default::default() };
        } else if let Some(e) = entry.downcast_ref::<String>() {
            lg = log::Info { ConsoleMsg: e.clone(), NodeName: sys.nodeName.lock().clone(), ..Default::default() };
        }
        sys.totalMessages.fetch_add(1, Ordering::SeqCst);

        sys.pubsub.Publish(lg.clone());
        {
            let _g = sys.RWMutex.write();
            // add log to ring buffer
            let mut buf = sys.logBuf.lock();
            buf.SetValue(lg);
            buf.Next();
        }
        let err = sys.console.Send(entry);
        if err.is_err() {
            sys.failedMessages.fetch_add(1, Ordering::SeqCst);
        }
        err
    }
}

// Target interface (logger::Target): forwards to the inherent methods above.
#[async_trait::async_trait]
impl logger::Target for HTTPConsoleLoggerSys {
    fn String(&self) -> String {
        HTTPConsoleLoggerSys::String(self)
    }
    fn Endpoint(&self) -> String {
        HTTPConsoleLoggerSys::Endpoint(self)
    }
    fn Stats(&self) -> types::TargetStats {
        HTTPConsoleLoggerSys::Stats(self)
    }
    async fn Init(&self, ctx: &Context) -> Result<()> {
        HTTPConsoleLoggerSys::Init(self, ctx)
    }
    fn IsOnline(&self, ctx: &Context) -> bool {
        HTTPConsoleLoggerSys::IsOnline(self, ctx)
    }
    fn Cancel(&self) {
        HTTPConsoleLoggerSys::Cancel(self)
    }
    fn Send(&self, ctx: &Context, entry: &dyn std::any::Any) -> Result<()> {
        self.sendEntry(ctx, entry)
    }
    fn Type(&self) -> types::TargetType {
        HTTPConsoleLoggerSys::Type(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
