//! PORT OF go-src/internal/logger/target/testlogger/testlogger.go (170 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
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
    fn name(&self) -> String;
    fn helper(&self) {}
    fn logf(&self, message: &str);
    fn errorf(&self, message: &str);
    fn fatalf(&self, message: &str);
}

pub const LOG_MESSAGE: i32 = 0;
pub const ERROR_MESSAGE: i32 = 1;
pub const FATAL_MESSAGE: i32 = 2;

// T is the test logger.
pub static T: std::sync::LazyLock<Arc<TestLogger>> = std::sync::LazyLock::new(|| Arc::new(TestLogger::default()));

// func init() — Go runs this automatically at package load; call testlogger::init() from test setup.
pub async fn init() {
    let _ = logger::add_system_target(&Ctx::background(), T.clone()).await;
}

#[derive(Default)]
pub struct TestLogger {
    current: parking_lot::Mutex<Option<Arc<dyn TB>>>,
    action: AtomicI32,
}

impl TestLogger {
    // SetLogTB will set the logger to output to tb.
    // Call the returned function to disable logging.
    pub fn set_log_tb(self: &Arc<Self>, tb: Arc<dyn TB>) -> Box<dyn FnOnce()> {
        self.set_tb(tb, LOG_MESSAGE)
    }

    // SetErrorTB will set the logger to output to tb.Error.
    // Call the returned function to disable logging.
    pub fn set_error_tb(self: &Arc<Self>, tb: Arc<dyn TB>) -> Box<dyn FnOnce()> {
        self.set_tb(tb, ERROR_MESSAGE)
    }

    // SetFatalTB will set the logger to output to tb.Panic.
    // Call the returned function to disable logging.
    pub fn set_fatal_tb(self: &Arc<Self>, tb: Arc<dyn TB>) -> Box<dyn FnOnce()> {
        self.set_tb(tb, FATAL_MESSAGE)
    }

    fn set_tb(self: &Arc<Self>, tb: Arc<dyn TB>, action: i32) -> Box<dyn FnOnce()> {
        let old = self.action.swap(action, Ordering::SeqCst);
        *self.current.lock() = Some(tb);
        let target = self.clone();
        Box::new(move || {
            *target.current.lock() = None;
            target.action.store(old, Ordering::SeqCst);
        })
    }

    pub fn string(&self) -> String {
        let tb = self.current.lock().clone();
        if let Some(tbb) = tb {
            return tbb.name();
        }
        String::new()
    }

    pub fn endpoint(&self) -> String {
        String::new()
    }

    pub fn stats(&self) -> types::TargetStats {
        types::TargetStats::default()
    }

    pub async fn initialize(&self, ctx: &Ctx) -> Result<()> {
        let _ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        Ok(())
    }

    pub fn is_online(&self, _ctx: tokio_util::sync::CancellationToken) -> bool {
        self.current.lock().is_some()
    }

    pub fn cancel(&self) {
        *self.current.lock() = None;
    }

    pub fn deliver_entry(&self, _ctx: tokio_util::sync::CancellationToken, entry: &dyn std::any::Any) -> Result<()> {
        let (logf, defer_exit) = self.sink();
        logf(format_entry(entry));
        if defer_exit {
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
                tbb.helper();
                (tb_sink(tbb, action), false)
            }
            None => (std_sink(action), action == FATAL_MESSAGE),
        }
    }

    pub fn type_(&self) -> types::TargetType {
        types::TARGET_CONSOLE
    }
}

// logger::Target interface: forwards to the inherent methods above.
#[async_trait::async_trait]
impl crate::internal::logger::Target for TestLogger {
    fn string(&self) -> String {
        TestLogger::string(self)
    }
    fn endpoint(&self) -> String {
        TestLogger::endpoint(self)
    }
    fn stats(&self) -> types::TargetStats {
        TestLogger::stats(self)
    }
    async fn initialize(&self, ctx: &Ctx) -> Result<()> {
        TestLogger::initialize(self, ctx).await
    }
    fn is_online(&self, ctx: &Ctx) -> bool {
        TestLogger::is_online(self, ctx.to_token())
    }
    fn cancel(&self) {
        TestLogger::cancel(self)
    }
    fn deliver_entry(&self, ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        TestLogger::deliver_entry(self, ctx.to_token(), entry)
    }
    fn type_(&self) -> types::TargetType {
        TestLogger::type_(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn tb_sink(tbb: Arc<dyn TB>, action: i32) -> Box<dyn Fn(String)> {
    match action {
        ERROR_MESSAGE => Box::new(move |message| tbb.errorf(&message)),
        FATAL_MESSAGE => Box::new(move |message| tbb.fatalf(&message)),
        _ => Box::new(move |message| tbb.logf(&message)),
    }
}

fn std_sink(action: i32) -> Box<dyn Fn(String)> {
    match action {
        ERROR_MESSAGE | FATAL_MESSAGE => Box::new(|message| {
            let _ = writeln!(std::io::stderr(), "{message}");
        }),
        _ => Box::new(|message| {
            let _ = writeln!(std::io::stdout(), "{message}");
        }),
    }
}

// formatEntry is the text of one log entry; its stack trace frames follow the message.
fn format_entry(entry: &dyn std::any::Any) -> String {
    let Some(log_entry) = entry.downcast_ref::<log::Entry>() else {
        // TODO(port): Go prints "%+v (%T)" of the dynamic value; no equivalent for &dyn Any
        return format!("{:?} ({:?})", entry, entry.type_id());
    };
    let Some(trace) = &log_entry.trace else { return format!("{}: {}", log_entry.level, log_entry.message) };
    let mut msg = format!("{}: {:?}", log_entry.level, trace.message);
    for (i, frame) in trace.source.iter().enumerate() {
        if i == 0 && frame.contains("logger.go:") {
            continue;
        }
        msg += &format!("\n{frame}");
    }
    msg
}
