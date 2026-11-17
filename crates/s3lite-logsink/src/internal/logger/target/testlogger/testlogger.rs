//! PORT OF go-src/internal/logger/target/testlogger/testlogger.go (170 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

use std::io::Write as _;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::admin_types::logger::log;
use crate::internal::logger;
use crate::internal::logger::target::loggertypes as types;

// Package testlogger contains an autoregistering logger that can be used to capture logging events
// for individual tests.
// This package should only be included by test files.
// To enable logging for a test, use:
//
//	func TestSomething(t *testing.T) {
//		defer testlogger.T.SetLogTB(t)()
//
// This cannot be used for parallel tests.

/// Minimal test-sink interface (the only part of Go's `testing.TB` the logger target uses).
pub trait TB: Send + Sync {
    fn Name(&self) -> String;
    fn Helper(&self) {}
    fn Logf(&self, msg: &str);
    fn Errorf(&self, msg: &str);
    fn Fatalf(&self, msg: &str);
}

pub const logMessage: i32 = 0;
pub const errorMessage: i32 = 1;
pub const fatalMessage: i32 = 2;

// T is the test logger.
pub static T: std::sync::LazyLock<Arc<testLogger>> = std::sync::LazyLock::new(|| Arc::new(testLogger::default()));

// func init() — Go runs this automatically at package load; call testlogger::init() from test setup.
pub async fn init() {
    let _ = logger::AddSystemTarget(&Ctx::background(), T.clone()).await;
}

#[derive(Default)]
pub struct testLogger {
    current: parking_lot::Mutex<Option<Arc<dyn TB>>>,
    action: AtomicI32,
}

impl testLogger {
    // SetLogTB will set the logger to output to tb.
    // Call the returned function to disable logging.
    pub fn SetLogTB(self: &Arc<Self>, tb: Arc<dyn TB>) -> Box<dyn FnOnce()> {
        self.setTB(tb, logMessage)
    }

    // SetErrorTB will set the logger to output to tb.Error.
    // Call the returned function to disable logging.
    pub fn SetErrorTB(self: &Arc<Self>, tb: Arc<dyn TB>) -> Box<dyn FnOnce()> {
        self.setTB(tb, errorMessage)
    }

    // SetFatalTB will set the logger to output to tb.Panic.
    // Call the returned function to disable logging.
    pub fn SetFatalTB(self: &Arc<Self>, tb: Arc<dyn TB>) -> Box<dyn FnOnce()> {
        self.setTB(tb, fatalMessage)
    }

    fn setTB(self: &Arc<Self>, tb: Arc<dyn TB>, action: i32) -> Box<dyn FnOnce()> {
        let old = self.action.swap(action, Ordering::SeqCst);
        *self.current.lock() = Some(tb);
        let t = self.clone();
        Box::new(move || {
            *t.current.lock() = None;
            t.action.store(old, Ordering::SeqCst);
        })
    }

    pub fn String(&self) -> String {
        let tb = self.current.lock().clone();
        if let Some(tbb) = tb {
            return tbb.Name();
        }
        String::new()
    }

    pub fn Endpoint(&self) -> String {
        String::new()
    }

    pub fn Stats(&self) -> types::TargetStats {
        types::TargetStats::default()
    }

    pub async fn Init(&self, ctx: &Ctx) -> Result<()> {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        Ok(())
    }

    pub fn IsOnline(&self, ctx: tokio_util::sync::CancellationToken) -> bool {
        self.current.lock().is_some()
    }

    pub fn Cancel(&self) {
        *self.current.lock() = None;
    }

    pub fn Send(&self, ctx: tokio_util::sync::CancellationToken, entry: &dyn std::any::Any) -> Result<()> {
        let (logf, deferExit) = self.sink();
        logf(formatEntry(entry));
        if deferExit {
            std::process::exit(1);
        }
        Ok(())
    }

    // sink is where entries go: the test sink when one is set, else the standard streams. The flag says the process
    // has to exit after the entry was written.
    fn sink(&self) -> (Box<dyn Fn(String)>, bool) {
        let tb = self.current.lock().clone();
        let action = self.action.load(Ordering::SeqCst);
        match tb {
            Some(tbb) => {
                tbb.Helper();
                (tbSink(tbb, action), false)
            }
            None => (stdSink(action), action == fatalMessage),
        }
    }

    pub fn Type(&self) -> types::TargetType {
        types::TargetConsole
    }
}

// logger::Target interface: forwards to the inherent methods above.
#[async_trait::async_trait]
impl crate::internal::logger::Target for testLogger {
    fn String(&self) -> String {
        testLogger::String(self)
    }
    fn Endpoint(&self) -> String {
        testLogger::Endpoint(self)
    }
    fn Stats(&self) -> types::TargetStats {
        testLogger::Stats(self)
    }
    async fn Init(&self, ctx: &Ctx) -> Result<()> {
        testLogger::Init(self, ctx).await
    }
    fn IsOnline(&self, ctx: &Ctx) -> bool {
        testLogger::IsOnline(self, ctx.to_token())
    }
    fn Cancel(&self) {
        testLogger::Cancel(self)
    }
    fn Send(&self, ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        testLogger::Send(self, ctx.to_token(), entry)
    }
    fn Type(&self) -> types::TargetType {
        testLogger::Type(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn tbSink(tbb: Arc<dyn TB>, action: i32) -> Box<dyn Fn(String)> {
    match action {
        errorMessage => Box::new(move |s| tbb.Errorf(&s)),
        fatalMessage => Box::new(move |s| tbb.Fatalf(&s)),
        _ => Box::new(move |s| tbb.Logf(&s)),
    }
}

fn stdSink(action: i32) -> Box<dyn Fn(String)> {
    match action {
        errorMessage | fatalMessage => Box::new(|s| {
            let _ = writeln!(std::io::stderr(), "{s}");
        }),
        _ => Box::new(|s| {
            let _ = writeln!(std::io::stdout(), "{s}");
        }),
    }
}

// formatEntry is the text of one log entry; its stack trace frames follow the message.
fn formatEntry(entry: &dyn std::any::Any) -> String {
    let Some(v) = entry.downcast_ref::<log::Entry>() else {
        // TODO(port): Go prints "%+v (%T)" of the dynamic value; no equivalent for &dyn Any
        return format!("{:?} ({:?})", entry, entry.type_id());
    };
    let Some(trace) = &v.Trace else { return format!("{}: {}", v.Level, v.Message) };
    let mut msg = format!("{}: {:?}", v.Level, trace.Message);
    for (i, m) in trace.Source.iter().enumerate() {
        if i == 0 && m.contains("logger.go:") {
            continue;
        }
        msg += &format!("\n{m}");
    }
    msg
}
