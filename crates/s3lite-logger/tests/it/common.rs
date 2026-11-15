//! Shared fixtures: the global gate, an in-memory log sink with fault injection and an output capture.
use anyhow::Result;
use parking_lot::{Mutex, MutexGuard};
use s3lite_gostd::vendor::context::{Background, Context};
use s3lite_logger::internal::logger::target::loggertypes::{TargetStats, TargetType, TargetConsole, TargetHTTP};
use s3lite_logger::internal::logger::{self as logger, LogSink};
use s3lite_madmin::logger::{audit, log};
use std::any::Any;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

static GATE: Mutex<()> = Mutex::new(());

/// Output capture shared with the logger's `Output` writer.
#[derive(Clone, Default)]
pub struct Capture(pub Arc<Mutex<Vec<u8>>>);

impl Capture {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock()).to_string()
    }
}

impl Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Holds the gate; dropping it restores the defaults for the next test.
pub struct Env {
    _gate: MutexGuard<'static, ()>,
    pub out: Capture,
    pub exits: Arc<Mutex<Vec<i32>>>,
}

fn reset() {
    use std::sync::atomic::Ordering::SeqCst;
    logger::DisableLog.store(false, SeqCst);
    logger::quietFlag.store(false, SeqCst);
    logger::jsonFlag.store(false, SeqCst);
    logger::anonFlag.store(false, SeqCst);
    logger::systemTargets.set(vec![]);
    logger::auditTargets.set(vec![]);
    *logger::consoleTgt.write() = None;
    logger::logOnce.IDMap.lock().clear();
    logger::SetHttpHooks(default_hooks());
}

fn default_hooks() -> logger::HttpHooks {
    logger::HttpHooks { DeploymentID: String::new, ServerVersion: String::new, SourceIP: |r| r.RemoteAddr.clone(), Response: |_| None }
}

pub fn env() -> Env {
    let gate = GATE.lock();
    reset();
    let out = Capture::default();
    *logger::Output.lock() = Box::new(out.clone());
    let exits = Arc::new(Mutex::new(Vec::new()));
    let e2 = exits.clone();
    *logger::ExitFunc.write() = Arc::new(move |code| e2.lock().push(code));
    Env { _gate: gate, out, exits }
}

impl Drop for Env {
    fn drop(&mut self) {
        reset();
        *logger::Output.lock() = Box::new(std::io::sink());
        *logger::ExitFunc.write() = Arc::new(|code| std::process::exit(code));
    }
}

pub fn ctx() -> Context {
    Background()
}

/// What a `MemSink` does when it is asked to send.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Ok,
    Fail,
    Panic,
}

/// A log target that records what it got.
pub struct MemSink {
    pub name: String,
    pub kind: TargetType,
    pub logs: Mutex<Vec<log::Entry>>,
    pub audits: Mutex<Vec<audit::Entry>>,
    pub mode: Mutex<Mode>,
    pub inits: AtomicUsize,
    pub cancels: AtomicUsize,
    pub init_fails: AtomicBool,
    pub init_panics: AtomicBool,
}

impl MemSink {
    pub fn new(name: &str, kind: TargetType) -> Arc<MemSink> {
        Arc::new(MemSink {
            name: name.to_string(),
            kind,
            logs: Mutex::new(Vec::new()),
            audits: Mutex::new(Vec::new()),
            mode: Mutex::new(Mode::Ok),
            inits: AtomicUsize::new(0),
            cancels: AtomicUsize::new(0),
            init_fails: AtomicBool::new(false),
            init_panics: AtomicBool::new(false),
        })
    }
    pub fn http(name: &str) -> Arc<MemSink> {
        MemSink::new(name, TargetHTTP)
    }
    pub fn console() -> Arc<MemSink> {
        MemSink::new("console", TargetConsole)
    }
    pub fn set_mode(&self, m: Mode) {
        *self.mode.lock() = m;
    }
    pub fn messages(&self) -> Vec<String> {
        self.logs.lock().iter().map(|e| e.Trace.as_ref().map(|t| t.Message.clone()).unwrap_or_else(|| e.Message.clone())).collect()
    }
}

#[async_trait::async_trait]
impl LogSink for MemSink {
    fn String(&self) -> String {
        self.name.clone()
    }
    fn Endpoint(&self) -> String {
        format!("mem://{}", self.name)
    }
    fn Stats(&self) -> TargetStats {
        TargetStats { QueueLength: 0, TotalMessages: self.logs.lock().len() as i64, FailedMessages: 0 }
    }
    async fn Init(&self, _ctx: &Context) -> Result<()> {
        self.inits.fetch_add(1, Ordering::SeqCst);
        if self.init_panics.load(Ordering::SeqCst) {
            panic!("init exploded");
        }
        if self.init_fails.load(Ordering::SeqCst) {
            anyhow::bail!("cannot connect");
        }
        Ok(())
    }
    fn IsOnline(&self, _ctx: &Context) -> bool {
        true
    }
    fn Cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
    }
    fn Send(&self, _ctx: &Context, entry: &dyn Any) -> Result<()> {
        match *self.mode.lock() {
            Mode::Panic => panic!("sink {} exploded", self.name),
            Mode::Fail => anyhow::bail!("sink {} is down", self.name),
            Mode::Ok => {}
        }
        if let Some(e) = entry.downcast_ref::<log::Entry>() {
            self.logs.lock().push(e.clone());
        } else if let Some(e) = entry.downcast_ref::<audit::Entry>() {
            self.audits.lock().push(e.clone());
        }
        Ok(())
    }
    fn Type(&self) -> TargetType {
        self.kind
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn system(sinks: &[&Arc<MemSink>]) {
    logger::systemTargets.set(sinks.iter().map(|s| (*s).clone() as Arc<dyn LogSink>).collect());
}

pub fn audit_targets(sinks: &[&Arc<MemSink>]) {
    logger::auditTargets.set(sinks.iter().map(|s| (*s).clone() as Arc<dyn LogSink>).collect());
}
