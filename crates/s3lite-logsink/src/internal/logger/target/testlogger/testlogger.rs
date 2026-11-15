//! PORT OF go-src/internal/logger/target/testlogger/testlogger.go (170 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Write as _;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::madmin::logger::log;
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
pub static T: once_cell::sync::Lazy<Arc<testLogger>> = once_cell::sync::Lazy::new(|| Arc::new(testLogger::default()));

// func init() — Go runs this automatically at package load; call testlogger::init() from test setup.
pub async fn init() {
    let _ = logger::AddSystemTarget(tokio_util::sync::CancellationToken::new(), T.clone()).await;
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

    pub async fn Init(&self, ctx: &crate::vendor::context::Context) -> Result<()> {
        let ctx: tokio_util::sync::CancellationToken = ctx.token.clone();
        Ok(())
    }

    pub fn IsOnline(&self, ctx: tokio_util::sync::CancellationToken) -> bool {
        self.current.lock().is_some()
    }

    pub fn Cancel(&self) {
        *self.current.lock() = None;
    }

    pub fn Send(&self, ctx: tokio_util::sync::CancellationToken, entry: &dyn std::any::Any) -> Result<()> {
        let tb = self.current.lock().clone();
        let logf: Box<dyn Fn(String)>;
        let mut deferExit = false;
        if let Some(tbb) = tb {
            tbb.Helper();
            match self.action.load(Ordering::SeqCst) {
                errorMessage => {
                    logf = Box::new(move |s| tbb.Errorf(&s));
                }
                fatalMessage => {
                    logf = Box::new(move |s| tbb.Fatalf(&s));
                }
                _ => {
                    logf = Box::new(move |s| tbb.Logf(&s));
                }
            }
        } else {
            match self.action.load(Ordering::SeqCst) {
                errorMessage => {
                    logf = Box::new(|s| {
                        let _ = writeln!(std::io::stderr(), "{}", s);
                    });
                }
                fatalMessage => {
                    logf = Box::new(|s| {
                        let _ = writeln!(std::io::stderr(), "{}", s);
                    });
                    deferExit = true;
                }
                _ => {
                    logf = Box::new(|s| {
                        let _ = writeln!(std::io::stdout(), "{}", s);
                    });
                }
            }
        }

        match entry.downcast_ref::<log::Entry>() {
            Some(v) => {
                match &v.Trace {
                    None => {
                        logf(format!("{}: {}", v.Level, v.Message));
                    }
                    Some(trace) => {
                        let mut msg = format!("{}: {:?}", v.Level, trace.Message);
                        for (i, m) in trace.Source.iter().enumerate() {
                            if i == 0 && m.contains("logger.go:") {
                                continue;
                            }
                            msg += &format!("\n{}", m);
                        }
                        logf(msg);
                    }
                }
            }
            None => {
                // TODO(port): Go prints "%+v (%T)" of the dynamic value; no equivalent for &dyn Any
                logf(format!("{:?} ({:?})", entry, entry.type_id()));
            }
        }
        if deferExit {
            std::process::exit(1);
        }
        Ok(())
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
    async fn Init(&self, ctx: &crate::vendor::context::Context) -> Result<()> {
        testLogger::Init(self, ctx).await
    }
    fn IsOnline(&self, ctx: &crate::vendor::context::Context) -> bool {
        testLogger::IsOnline(self, ctx.token.clone())
    }
    fn Cancel(&self) {
        testLogger::Cancel(self)
    }
    fn Send(&self, ctx: &crate::vendor::context::Context, entry: &dyn std::any::Any) -> Result<()> {
        testLogger::Send(self, ctx.token.clone(), entry)
    }
    fn Type(&self) -> types::TargetType {
        testLogger::Type(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
